use std::time::Duration;

use jubbio_rs::{permissions::Permissions, Client, PermissionOverwrite};
use serde_json::{json, Value};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    task::JoinHandle,
};

/// Answers one request with `response` and returns its method and path, and its body.
async fn mock_api(response: Value) -> (Client, JoinHandle<(String, String)>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let request = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut received = Vec::new();
        loop {
            assert!(stream.read_buf(&mut received).await.unwrap() > 0);
            let text = String::from_utf8_lossy(&received).into_owned();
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
            let body = body.to_owned();
            let line = head.lines().next().unwrap();
            let line = line.trim_end_matches(" HTTP/1.1").to_owned();
            let json = response.to_string();
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{json}",
                json.len()
            );
            stream.write_all(response.as_bytes()).await.unwrap();
            return (line, body);
        }
    });
    (Client::builder("t").api_url(url).build().unwrap(), request)
}

fn json_of(body: &str) -> Value {
    serde_json::from_str(body).unwrap()
}

#[tokio::test]
async fn channel_groups_are_flattened() {
    let (client, request) = mock_api(json!([
        {"category_id": 10, "category_name": "A", "channels": [
            {"id": 1, "name": "one", "type": "text"},
            {"id": "2", "name": "two", "type": 2, "parent_id": "11"}
        ]},
        {"category_name": "none", "channels": [{"id": 3, "type": "new-type"}]},
        {"id": "4", "name": "plain", "type": 0, "topic": "t"}
    ]))
    .await;
    let channels = client.rest.get_guild_channels("9").await.unwrap();
    assert_eq!(request.await.unwrap().0, "GET /bot/guilds/9/channels");

    let summary: Vec<_> = channels
        .iter()
        .map(|c| (c.id.as_deref().unwrap(), c.channel_type, c.category()))
        .collect();
    assert_eq!(
        summary,
        [
            ("1", Some(0), Some("10")),
            ("2", Some(2), Some("11")),
            ("3", None, None),
            ("4", Some(0), None)
        ]
    );
    assert_eq!(channels[3].topic.as_deref(), Some("t"));
}

#[tokio::test]
async fn creates_a_private_channel_in_a_category() {
    let (client, request) = mock_api(json!({"id": 5})).await;
    let access = Permissions::VIEW_CHANNEL | Permissions::SEND_MESSAGES;
    let overwrites = [
        PermissionOverwrite::role("9").deny(Permissions::VIEW_CHANNEL),
        PermissionOverwrite::member("7").allow(access),
    ];
    let payload = json!({"name": "help", "parent_id": "3", "permission_overwrites": overwrites});
    let channel = client.rest.create_channel("9", &payload).await.unwrap();
    assert_eq!(channel.id.as_deref(), Some("5"));

    let (line, body) = request.await.unwrap();
    assert_eq!(line, "POST /bot/guilds/9/channels");
    assert_eq!(
        json_of(&body),
        json!({"name": "help", "type": 0, "category_id": "3", "permission_overwrites": [
            {"id": "9", "type": 0, "allow": "0", "deny": "1024"},
            {"id": "7", "type": 1, "allow": "3072", "deny": "0"}
        ]})
    );
}

#[tokio::test]
async fn sets_channel_permissions() {
    let (client, request) = mock_api(json!({})).await;
    let overwrite = PermissionOverwrite::member("7").deny(Permissions::SEND_MESSAGES);
    let rest = &client.rest;
    rest.edit_channel_permissions("4", &overwrite)
        .await
        .unwrap();
    let (line, body) = request.await.unwrap();
    assert_eq!(line, "PUT /bot/channels/4/permissions/7");
    assert_eq!(json_of(&body)["deny"], "2048");
}

#[tokio::test]
async fn moderation_requests_carry_the_reason() {
    let (client, request) = mock_api(json!({})).await;
    let rest = &client.rest;
    rest.kick_member("9", "7", Some("a b&c=ç")).await.unwrap();
    let (line, body) = request.await.unwrap();
    assert_eq!(
        line,
        "DELETE /bot/guilds/9/members/7?reason=a%20b%26c%3D%C3%A7"
    );
    assert_eq!(body, "");

    let (client, request) = mock_api(json!({})).await;
    let day = Duration::from_secs(86_400);
    client.rest.ban_member("9", "7", day, None).await.unwrap();
    let (line, body) = request.await.unwrap();
    assert_eq!(line, "PUT /bot/guilds/9/bans/7");
    assert_eq!(json_of(&body), json!({"delete_message_seconds": 86_400}));

    let (client, request) = mock_api(json!({})).await;
    let rest = &client.rest;
    rest.timeout_member("9", "7", day, Some("spam"))
        .await
        .unwrap();
    let (line, body) = request.await.unwrap();
    let body = json_of(&body);
    assert_eq!(line, "POST /bot/guilds/9/members/7/timeout");
    assert_eq!(body["reason"], "spam");
    assert!(body["until"].as_str().unwrap().ends_with('Z'));
}

#[tokio::test]
async fn member_pages_and_roles_are_read() {
    let (client, request) = mock_api(json!({
        "members": [
            {"user": {"id": 7}, "roles": ["1", 2], "permissions": "8"},
            {"user": {"id": 8}, "roles": [{"id": 3, "name": "staff"}]},
            {"roles": null}
        ],
        "page_info": {"has_more": true, "cursor": "n/x"}
    }))
    .await;
    let page = client.rest.get_members("9", 50, Some("a/b")).await.unwrap();
    assert_eq!(
        request.await.unwrap().0,
        "GET /bot/guilds/9/members?flat=true&limit=50&cursor=a%2Fb"
    );
    assert_eq!(page.members[0].roles, ["1", "2"]);
    assert!(page.members[0]
        .permissions()
        .allows(Permissions::BAN_MEMBERS));
    assert_eq!(page.members[1].roles, ["3"]);
    assert_eq!(page.members[1].permissions(), Permissions::default());
    assert_eq!(page.page_info.cursor.as_deref(), Some("n/x"));
}

#[tokio::test]
async fn commands_need_an_application_id_that_can_be_set_later() {
    let (mut client, request) = mock_api(json!({})).await;
    let command = json!({"name": "ping"});
    assert!(client
        .rest
        .create_guild_command("9", &command)
        .await
        .is_err());
    client.rest.set_application_id("20");
    client
        .rest
        .create_guild_command("9", &command)
        .await
        .unwrap();
    assert_eq!(
        request.await.unwrap().0,
        "POST /applications/20/guilds/9/commands"
    );
}
