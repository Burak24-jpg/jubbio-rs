use jubbio_rs::{
    permissions::Permissions, Client, CreateMessage, Interaction, InteractionResponseType,
};
use serde_json::{json, Value};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    task::JoinHandle,
};

/// Answers one request with `{}` and returns its request line and JSON body.
async fn mock_api() -> (Client, JoinHandle<(String, Value)>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/api/v1", listener.local_addr().unwrap());
    let request = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut received = Vec::new();
        loop {
            assert!(stream.read_buf(&mut received).await.unwrap() > 0);
            let text = String::from_utf8_lossy(&received);
            let Some((head, body)) = text.split_once("\r\n\r\n") else {
                continue;
            };
            let length = head
                .lines()
                .find_map(|line| line.strip_prefix("content-length: "))
                .map_or(0, |value| value.parse().unwrap());
            if body.len() < length {
                continue;
            }
            let line = head.lines().next().unwrap().to_owned();
            let body = serde_json::from_str(body).unwrap();
            stream
                .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}")
                .await
                .unwrap();
            return (line, body);
        }
    });
    (Client::builder("t").api_url(url).build().unwrap(), request)
}

fn interaction() -> Interaction {
    // IDs arrive both as numbers and as strings.
    serde_json::from_value(json!({
        "id": 10, "application_id": "20", "type": 2, "token": "secret",
        "guild_id": "30", "channel_id": 40, "data": {"name": "ping"}
    }))
    .unwrap()
}

#[tokio::test]
async fn replies_to_an_interaction() {
    let (client, request) = mock_api().await;
    let data = serde_json::to_value(CreateMessage::new("Pong")).unwrap();
    client
        .rest
        .create_interaction_response(
            &interaction(),
            InteractionResponseType::ChannelMessage,
            Some(&data),
        )
        .await
        .unwrap();
    let (line, body) = request.await.unwrap();
    assert_eq!(
        line,
        "POST /api/v1/interactions/10/secret/callback HTTP/1.1"
    );
    assert_eq!(body, json!({"type": 4, "data": {"content": "Pong"}}));
}

#[tokio::test]
async fn edits_public_response_through_the_channel() {
    let (client, request) = mock_api().await;
    client
        .rest
        .edit_interaction_response(&interaction(), &json!({"content": "done"}), false)
        .await
        .unwrap();
    let (line, body) = request.await.unwrap();
    assert_eq!(
        line,
        "POST /api/v1/bot/guilds/30/channels/40/messages HTTP/1.1"
    );
    assert_eq!(body, json!({"content": "done", "interaction_id": "10"}));
}

#[tokio::test]
async fn edits_ephemeral_response_through_the_webhook() {
    let (client, request) = mock_api().await;
    client
        .rest
        .edit_interaction_response(&interaction(), &json!({"content": "done"}), true)
        .await
        .unwrap();
    let (line, body) = request.await.unwrap();
    assert_eq!(
        line,
        "PATCH /api/v1/interactions/webhooks/20/secret/messages/@original HTTP/1.1"
    );
    assert_eq!(body, json!({"content": "done", "flags": 64}));
}

#[tokio::test]
async fn transport_errors_do_not_leak_the_interaction_token() {
    let client = Client::builder("t")
        .api_url("http://127.0.0.1:1")
        .build()
        .unwrap();
    let error = client
        .rest
        .defer_interaction(&interaction(), false)
        .await
        .unwrap_err();
    assert!(!format!("{error} {error:?}").contains("secret"));
}

#[test]
fn administrators_are_allowed_everything() {
    let admin = Permissions::ADMINISTRATOR;
    assert!(admin.allows(Permissions::BAN_MEMBERS));
    assert!(!admin.contains(Permissions::BAN_MEMBERS));
    assert_eq!(Permissions::PRIORITY_SPEAKER.bits(), 1 << 43);
}

fn with_data(data: Value) -> Interaction {
    serde_json::from_value(json!({
        "id": 1, "application_id": 2, "type": 3, "token": "t", "data": data,
        "member": {"user": {"id": 7}, "roles": []},
        "message": {"id": "5", "content": null}
    }))
    .unwrap()
}

#[test]
fn reads_commands_components_and_modals() {
    let command = with_data(json!({"name": "role", "options": [
        {"type": 1, "name": "add", "options": [{"type": 6, "name": "user", "value": "42"}]}
    ]}));
    assert_eq!(command.sender().unwrap().id.as_deref(), Some("7"));
    assert_eq!(command.command_name(), Some("role"));
    assert_eq!(command.subcommand(), ["add"]);
    assert_eq!(command.option("user"), Some(&json!("42")));
    assert_eq!(command.option("other"), None);
    assert_eq!(command.custom_id(), None);

    let menu = with_data(json!({"custom_id": "topic", "values": ["a", "b"]}));
    assert_eq!(menu.custom_id(), Some("topic"));
    assert_eq!(menu.values(), ["a", "b"]);
    assert_eq!(menu.modal_value("reason"), None);

    let rows = json!([{"components": [{"custom_id": "reason", "value": "hi"}]}]);
    let modal = with_data(json!({"custom_id": "form", "components": rows}));
    assert_eq!(modal.modal_value("reason").as_deref(), Some("hi"));
    let modal = with_data(json!({"custom_id": "form", "values": [rows.to_string()]}));
    assert_eq!(modal.modal_value("reason").as_deref(), Some("hi"));

    // Interactions without data must not panic.
    let empty = interaction();
    assert!(empty.values().is_empty() && empty.subcommand().is_empty());
}
