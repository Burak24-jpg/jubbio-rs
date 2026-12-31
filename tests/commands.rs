use std::sync::{Arc, Mutex};

use jubbio_rs::{
    builders::{ButtonBuilder, EmbedBuilder, ModalBuilder, SlashCommandBuilder},
    commands::{Commands, Context, HandlerResult},
    Client, CreateMessage, Interaction, RestClient,
};
use serde_json::{json, Value};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

type Requests = Arc<Mutex<Vec<(String, Value)>>>;

/// Answers every request with `{}` and records its method, path and JSON body.
async fn mock_api() -> (RestClient, Requests) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let requests = Requests::default();
    let log = requests.clone();
    tokio::spawn(async move {
        loop {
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
                let line = head.lines().next().unwrap();
                let line = line.trim_end_matches(" HTTP/1.1").to_owned();
                let body = serde_json::from_str(body).unwrap();
                log.lock().unwrap().push((line, body));
                break;
            }
            stream
                .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}")
                .await
                .unwrap();
        }
    });
    let client = Client::builder("t")
        .api_url(url)
        .application_id("20")
        .build();
    (client.unwrap().rest, requests)
}

fn interaction(kind: u8, data: Value) -> Interaction {
    serde_json::from_value(json!({
        "id": "10", "application_id": "20", "type": kind, "token": "secret",
        "guild_id": "30", "channel_id": "40", "data": data
    }))
    .unwrap()
}

fn context(rest: &RestClient) -> Context {
    let interaction = interaction(2, json!({ "name": "test" }));
    Context::new(rest.clone(), interaction, Arc::new(()))
}

const CALLBACK: &str = "POST /interactions/10/secret/callback";
const FOLLOWUP: &str = "POST /interactions/webhooks/20/secret";

#[track_caller]
fn assert_requests(requests: &Requests, expected: &[(&str, Value)]) {
    let requests = std::mem::take(&mut *requests.lock().unwrap());
    let requests: Vec<_> = requests.iter().map(|(l, b)| (l.as_str(), b)).collect();
    let expected: Vec<_> = expected.iter().map(|(l, b)| (*l, b)).collect();
    assert_eq!(requests, expected);
}

/// Records which handler ran and with which argument.
async fn record(ctx: Context<Mutex<Vec<String>>>, name: &str) -> HandlerResult {
    let argument = ctx.argument().unwrap_or("-");
    let entry = format!("{name} {argument}");
    ctx.state.lock().unwrap().push(entry);
    Ok(())
}

#[tokio::test]
async fn interactions_reach_the_right_handler() {
    let (rest, _) = mock_api().await;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let state = seen.clone();
    let commands = Commands::with_state(Mutex::new(Vec::new()))
        .command(SlashCommandBuilder::new("close", ""), |c| {
            record(c, "command")
        })
        .component("close", |c| record(c, "button"))
        .component("close:all", |c| record(c, "button-all"))
        .modal("close", |c| record(c, "modal"))
        .component("list", move |ctx| {
            let state = state.clone();
            async move {
                state.lock().unwrap().append(&mut ctx.state.lock().unwrap());
                Ok(())
            }
        });

    for (kind, data, handled) in [
        (2, json!({ "name": "close" }), true),
        (3, json!({ "custom_id": "close" }), true),
        (3, json!({ "custom_id": "close:42:x" }), true),
        (3, json!({ "custom_id": "close:all:7" }), true),
        (5, json!({ "custom_id": "close:9" }), true),
        (2, json!({ "name": "close:42" }), false),
        (3, json!({ "custom_id": "closed" }), false),
        (3, json!({}), false),
        (4, json!({ "name": "close" }), false),
        (3, json!({ "custom_id": "list" }), true),
    ] {
        let interaction = interaction(kind, data.clone());
        assert_eq!(
            commands.dispatch(&rest, interaction).await,
            handled,
            "{data}"
        );
    }
    assert_eq!(
        *seen.lock().unwrap(),
        [
            "command -",
            "button -",
            "button 42:x",
            "button-all 7",
            "modal 9"
        ]
    );
}

#[tokio::test]
async fn failing_handlers_are_reported() {
    let (rest, _) = mock_api().await;
    let errors = Arc::new(Mutex::new(Vec::new()));
    let log = errors.clone();
    let commands = Commands::new()
        .command(SlashCommandBuilder::new("bad", ""), |_| async {
            Err("oops".into())
        })
        .on_error(move |name, error| log.lock().unwrap().push(format!("{name}: {error}")));
    let interaction = interaction(2, json!({ "name": "bad" }));
    assert!(commands.dispatch(&rest, interaction).await);
    assert_eq!(*errors.lock().unwrap(), ["bad: oops"]);
}

#[tokio::test]
async fn first_reply_answers_and_later_ones_follow_up() {
    let (rest, requests) = mock_api().await;
    let ctx = context(&rest);
    ctx.reply("one").await.unwrap();
    ctx.reply_private("two").await.unwrap();
    assert_requests(
        &requests,
        &[
            (CALLBACK, json!({ "type": 4, "data": { "content": "one" } })),
            (FOLLOWUP, json!({ "content": "two", "flags": 64 })),
        ],
    );
}

#[tokio::test]
async fn replies_after_defer_fill_in_the_answer() {
    let (rest, requests) = mock_api().await;
    let ctx = context(&rest);
    ctx.defer_private().await.unwrap();
    ctx.reply("done").await.unwrap();
    ctx.reply("more").await.unwrap();
    assert_requests(
        &requests,
        &[
            (CALLBACK, json!({ "type": 5, "data": { "flags": 64 } })),
            (
                "PATCH /interactions/webhooks/20/secret/messages/@original",
                json!({ "content": "done", "flags": 64 }),
            ),
            (FOLLOWUP, json!({ "content": "more" })),
        ],
    );

    let ctx = context(&rest);
    ctx.defer().await.unwrap();
    ctx.reply_private("done").await.unwrap();
    assert_requests(
        &requests,
        &[
            (CALLBACK, json!({ "type": 5 })),
            (
                "POST /bot/guilds/30/channels/40/messages",
                json!({ "content": "done", "flags": 0, "interaction_id": "10" }),
            ),
        ],
    );
}

#[tokio::test]
async fn updates_messages_and_opens_modals() {
    let (rest, requests) = mock_api().await;
    let button = ButtonBuilder::new("b", "B").build();
    let message = CreateMessage::from(EmbedBuilder::new().title("T")).row(vec![button.clone()]);
    context(&rest).update(message).await.unwrap();
    let modal = ModalBuilder::new("m", "M");
    context(&rest).show_modal(modal).await.unwrap();
    assert_requests(
        &requests,
        &[
            (
                CALLBACK,
                json!({ "type": 7, "data": {
                    "embeds": [{ "title": "T" }],
                    "components": [{ "type": 1, "components": [button] }]
                }}),
            ),
            (
                CALLBACK,
                json!({ "type": 9, "data": { "custom_id": "m", "title": "M", "components": [] } }),
            ),
        ],
    );
}

#[tokio::test]
async fn registers_commands_in_a_server_or_globally() {
    let (rest, requests) = mock_api().await;
    let ping = SlashCommandBuilder::new("ping", "Pong");
    let definition = ping.clone().build();
    let commands = Commands::new().command(ping, |_| async { Ok(()) });
    commands.register(&rest, Some("30")).await.unwrap();
    commands.register(&rest, None).await.unwrap();
    assert_requests(
        &requests,
        &[
            (
                "POST /applications/20/guilds/30/commands",
                definition.clone(),
            ),
            ("POST /applications/20/commands", definition),
        ],
    );
}
