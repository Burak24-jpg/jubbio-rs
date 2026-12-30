use jubbio_rs::{Client, FileUpload, Interaction};
use serde_json::json;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    task::JoinHandle,
};

/// Answers one request per status and returns the raw requests.
async fn mock_api(statuses: Vec<&'static str>) -> (Client, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let requests = tokio::spawn(async move {
        let mut requests = Vec::new();
        for status in statuses {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut received = Vec::new();
            // A multipart body ends with "--boundary--\r\n".
            while !received.ends_with(b"--\r\n") {
                assert!(stream.read_buf(&mut received).await.unwrap() > 0);
            }
            let response = format!(
                "HTTP/1.1 {status}\r\nretry-after: 0.01\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{{}}"
            );
            stream.write_all(response.as_bytes()).await.unwrap();
            requests.push(String::from_utf8(received).unwrap());
        }
        requests
    });
    (Client::builder("t").api_url(url).build().unwrap(), requests)
}

fn assert_field(request: &str, name: &str, value: &str) {
    let field = format!("name=\"{name}\"\r\n\r\n{value}\r\n");
    assert!(request.contains(&field), "no {field:?} in {request}");
}

#[tokio::test]
async fn sends_fields_and_files_again_after_a_rate_limit() {
    let (client, requests) = mock_api(vec!["429 Too Many Requests", "200 OK"]).await;
    let payload = json!({
        "content": "see file", "embeds": [{"title": "T"}], "flags": 4, "components": null,
        "message_reference": {"message_id": "77"}
    });
    let file = FileUpload::new("a.txt", "hello").content_type("text/plain");
    client
        .rest
        .create_message_with_files("1", "2", &payload, &[file])
        .await
        .unwrap();

    let requests = requests.await.unwrap();
    assert_eq!(requests.len(), 2);
    for request in &requests {
        assert!(request.starts_with("POST /bot/guilds/1/channels/2/messages "));
        assert_field(request, "content", "see file");
        assert_field(request, "embeds", r#"[{"title":"T"}]"#);
        assert_field(request, "flags", "4");
        assert_field(request, "reply_to_id", "77");
        assert!(!request.contains("components"));
        assert!(request.contains(
            "name=\"files\"; filename=\"a.txt\"\r\nContent-Type: text/plain\r\n\r\nhello\r\n"
        ));
    }
}

#[tokio::test]
async fn deferred_interactions_can_be_answered_with_files() {
    let interaction: Interaction = serde_json::from_value(json!({
        "id": "10", "application_id": "20", "type": 2, "token": "secret",
        "guild_id": "30", "channel_id": "40"
    }))
    .unwrap();
    let direct = Interaction {
        guild_id: None,
        ..interaction.clone()
    };
    let (client, requests) = mock_api(vec!["200 OK", "200 OK"]).await;
    let files = [FileUpload::new("a.bin", vec![65])];
    for interaction in [&interaction, &direct] {
        client
            .rest
            .edit_interaction_response_with_files(interaction, &json!({}), &files)
            .await
            .unwrap();
    }
    let requests = requests.await.unwrap();
    assert!(requests[0].starts_with("POST /bot/guilds/30/channels/40/messages "));
    assert_field(&requests[0], "interaction_id", "10");
    assert!(requests[1].starts_with("POST /interactions/webhooks/20/secret "));
    assert!(requests[1].contains("name=\"files[0]\"; filename=\"a.bin\""));
}
