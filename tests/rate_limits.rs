use std::time::{Duration, Instant};

use jubbio_rs::{Client, Error};
use serde_json::json;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    task::JoinHandle,
};

/// Answers one request per response and returns the raw requests with their arrival times.
async fn mock_api(
    responses: Vec<(&'static str, &'static str)>,
) -> (Client, JoinHandle<Vec<(Instant, String)>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let requests = tokio::spawn(async move {
        let mut requests = Vec::new();
        for (head, body) in responses {
            let (mut stream, _) = listener.accept().await.unwrap();
            let arrived = Instant::now();
            let mut received = Vec::new();
            while !is_complete(&received) {
                assert!(stream.read_buf(&mut received).await.unwrap() > 0);
            }
            let length = body.len();
            let response = format!(
                "HTTP/1.1 {head}\r\ncontent-length: {length}\r\nconnection: close\r\n\r\n{body}"
            );
            stream.write_all(response.as_bytes()).await.unwrap();
            requests.push((arrived, String::from_utf8(received).unwrap()));
        }
        requests
    });
    (Client::builder("t").api_url(url).build().unwrap(), requests)
}

fn is_complete(received: &[u8]) -> bool {
    let text = String::from_utf8_lossy(received);
    let Some((head, body)) = text.split_once("\r\n\r\n") else {
        return false;
    };
    let length = head
        .lines()
        .find_map(|line| line.strip_prefix("content-length: "))
        .map_or(0, |value| value.parse().unwrap());
    body.len() >= length
}

#[tokio::test]
async fn waits_and_resends_the_same_request() {
    let (client, requests) = mock_api(vec![
        ("429 Too Many Requests", r#"{"retry_after": 0.2}"#),
        ("200 OK", r#"{"id": 5}"#),
    ])
    .await;
    let message = client
        .rest
        .create_message("1", "2", &json!({"content": "hi"}))
        .await
        .unwrap();
    assert_eq!(message.id.as_deref(), Some("5"));

    let requests = requests.await.unwrap();
    assert!(requests[1].0 - requests[0].0 >= Duration::from_millis(200));
    assert!(requests[0].1.ends_with(r#"{"content":"hi"}"#));
    assert_eq!(requests[0].1, requests[1].1);
}

#[tokio::test]
async fn uses_the_retry_after_header_without_a_json_body() {
    let (client, requests) = mock_api(vec![
        ("429 Too Many Requests\r\nRetry-After: 0.2", "slow down"),
        ("200 OK", "{}"),
    ])
    .await;
    client.rest.delete_message("1", "2", "3").await.unwrap();
    let requests = requests.await.unwrap();
    let waited = requests[1].0 - requests[0].0;
    // The fallback without a usable header would be one second.
    assert!(waited >= Duration::from_millis(200) && waited < Duration::from_secs(1));
}

#[tokio::test]
async fn gives_up_after_three_retries() {
    let limited = ("429 Too Many Requests", r#"{"retry_after": 0.01}"#);
    let (client, requests) = mock_api(vec![limited; 4]).await;
    // Spawning also proves that requests can move between threads while they wait.
    let call = tokio::spawn(async move { client.rest.current_user().await });
    let error = call.await.unwrap().unwrap_err();
    assert!(matches!(error, Error::Api { status: 429, .. }));
    assert_eq!(requests.await.unwrap().len(), 4);
}

/// Exhausts the retries on one route, then calls another route through a clone.
async fn delay_on_other_route(limited: &'static str) -> Duration {
    let mut responses = vec![("429 Too Many Requests", r#"{"retry_after": 0.01}"#); 3];
    responses.push(("429 Too Many Requests", limited));
    responses.push(("200 OK", "{}"));
    let (client, requests) = mock_api(responses).await;
    client.rest.current_user().await.unwrap_err();
    client.clone().rest.get_member("1", "2").await.unwrap();
    let requests = requests.await.unwrap();
    requests[4].0 - requests[3].0
}

#[tokio::test]
async fn only_global_limits_delay_other_routes() {
    let limit = Duration::from_millis(1500);
    let (global, route) = tokio::join!(
        delay_on_other_route(r#"{"retry_after": 1.5, "global": true}"#),
        delay_on_other_route(r#"{"retry_after": 1.5}"#),
    );
    assert!(global >= limit, "{global:?}");
    assert!(route < limit, "{route:?}");
}
