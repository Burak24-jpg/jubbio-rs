use futures_util::{SinkExt, StreamExt};
use jubbio_rs::{
    gateway::GatewayConnection, sharding::ShardConfig, Error, GatewayBuilder, Intents, VoiceOptions,
};
use serde_json::{json, Value};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::{
    accept_async,
    tungstenite::{protocol::CloseFrame, Message},
    WebSocketStream,
};

type Server = WebSocketStream<TcpStream>;

async fn listen() -> (TcpListener, GatewayBuilder) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    let intents = Intents::GUILDS | Intents::GUILD_MESSAGES;
    (
        listener,
        GatewayBuilder::new("test-token", intents).url(url),
    )
}

/// Accepts a connection, sends HELLO and returns the client's identify payload.
async fn handshake(listener: &TcpListener, heartbeat_ms: u64) -> (Server, Value) {
    let (stream, _) = listener.accept().await.unwrap();
    let mut server = accept_async(stream).await.unwrap();
    let hello = json!({"op": 10, "d": {"heartbeat_interval": heartbeat_ms}});
    send(&mut server, hello.to_string()).await;
    let identify = receive(&mut server).await;
    (server, identify)
}

async fn send(server: &mut Server, text: String) {
    server.send(Message::Text(text.into())).await.unwrap();
}

async fn receive(server: &mut Server) -> Value {
    let message = server.next().await.unwrap().unwrap();
    serde_json::from_str(message.to_text().unwrap()).unwrap()
}

async fn close(server: &mut Server, code: u16) {
    let frame = CloseFrame {
        code: code.into(),
        reason: "bye".into(),
    };
    server.close(Some(frame)).await.unwrap();
}

#[tokio::test]
async fn identifies_dispatches_and_heartbeats() {
    let (listener, builder) = listen().await;
    let mut gateway = builder.shard(ShardConfig::new(1, 2).unwrap()).connect();

    let (mut server, identify) = handshake(&listener, 50).await;
    assert_eq!(
        identify,
        json!({"op": 2, "d": {"token": "Bot test-token", "intents": 513, "shard": [1, 2]}})
    );

    let ready = json!({"op": 0, "t": "READY", "s": 1, "d": {}});
    let message = json!({"op": 0, "t": "MESSAGE_CREATE", "s": 2, "d": {"content": "hi"}});
    send(&mut server, format!("{ready}\n{message}\n")).await;
    assert_eq!(gateway.next_event().await.unwrap().unwrap().name, "READY");
    let event = gateway.next_event().await.unwrap().unwrap();
    assert_eq!(event.name, "MESSAGE_CREATE");
    assert_eq!(event.data["content"], "hi");

    assert_eq!(receive(&mut server).await, json!({"op": 1, "d": 2}));

    close(&mut server, 1000).await;
    assert!(gateway.next_event().await.is_none());
}

#[tokio::test]
async fn reconnects_on_request_and_after_silence_but_not_after_bad_token() {
    let (listener, builder) = listen().await;
    let mut gateway = builder.connect();

    let (mut server, _) = handshake(&listener, 60_000).await;
    send(&mut server, json!({"op": 7}).to_string()).await;

    // This server never acknowledges heartbeats.
    let (_silent, _) = handshake(&listener, 50).await;

    let (mut server, _) = handshake(&listener, 60_000).await;
    close(&mut server, 4004).await;
    assert!(matches!(
        gateway.next_event().await,
        Some(Err(Error::GatewayClosed { code: 4004, .. }))
    ));
    assert!(gateway.next_event().await.is_none());
}

#[tokio::test]
async fn invalid_session_with_fatal_code_is_reported() {
    let (listener, builder) = listen().await;
    let mut gateway = builder.connect();
    let (mut server, _) = handshake(&listener, 60_000).await;
    let invalid = json!({"op": 9, "d": {"code": 4014, "message": "intents"}});
    send(&mut server, invalid.to_string()).await;
    assert!(matches!(
        gateway.next_event().await,
        Some(Err(Error::GatewayClosed { code: 4014, .. }))
    ));
}

#[tokio::test]
async fn dropping_the_gateway_disconnects() {
    let (listener, builder) = listen().await;
    let gateway = builder.connect();
    let (mut server, _) = handshake(&listener, 60_000).await;
    drop(gateway);
    assert!(!matches!(server.next().await, Some(Ok(_))));
}

#[tokio::test]
async fn voice_commands_wait_until_ready() {
    let (listener, builder) = listen().await;
    let gateway = builder.connect();
    let sender = gateway.sender();
    let options = VoiceOptions {
        self_mute: false,
        self_deaf: true,
    };
    sender.join_voice("1", "2", options).unwrap();
    sender.leave_voice("1").unwrap();

    // The first payload is still the identify.
    let (mut server, identify) = handshake(&listener, 60_000).await;
    assert_eq!(identify["op"], 2);
    let ready = json!({"op": 0, "t": "READY", "s": 1, "d": {}});
    send(&mut server, ready.to_string()).await;
    assert_eq!(
        receive(&mut server).await,
        json!({"op": 4, "d": {
            "guild_id": "1", "channel_id": "2", "self_mute": false, "self_deaf": true
        }})
    );
    assert_eq!(receive(&mut server).await["d"]["channel_id"], Value::Null);
}

/// Needs network access: `cargo test --test gateway -- --ignored`. Sends no token.
#[tokio::test]
#[ignore]
async fn live_gateway_sends_hello() {
    let mut connection = GatewayConnection::connect("wss://realtime.jubbio.com/ws/bot")
        .await
        .unwrap();
    let text = connection.next_text().await.unwrap().unwrap();
    let hello: Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
    assert_eq!(hello["op"], 10);
    assert!(hello["d"]["heartbeat_interval"].as_u64().unwrap() > 0);
}
