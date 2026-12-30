# jubbio-rs

English | [Türkçe](README.tr.md)

An async Rust library for writing Jubbio bots.

This is a community project. It isn't made, sponsored or endorsed by Jubbio, and the Jubbio name and marks belong to their owners.

## What works

- **Messages:** send, edit, delete, bulk delete and list them, attach files, pin, and add reactions. Reactions need the `:shortcode:` form of an emoji.
- **DMs:** to a user, or to a DM channel you already have.
- **Slash commands:** add, list, replace and delete them, globally or per server. You need the application ID for these.
- **Interactions:** reply, defer, edit, delete and follow up, with files if you want. There are helpers for reading command options, select menus and modals.
- **Server management:** channels and their permissions, roles, members, timeouts, kicks, bans, invites, webhooks and the audit log.
- **Gateway:** typed events, intents, heartbeats and automatic reconnects. Rarer events arrive as `Event::Other`.
- **Voice:** join a channel, play audio, leave. It's behind the `voice` feature.
- **Builders** for embeds, buttons, select menus, modals, text inputs and slash commands. They produce plain JSON.

If Jubbio rate-limits a request, the client waits and tries again, up to three times.

Models have typed fields for the common data, and anything else ends up in `extra`. There's also a small event registry, a channel-based collector and a permissions type.

Some things are missing. A dropped gateway connection can't be resumed, and the sharding module only plans shards; starting the processes is up to you.

### How well tested is it?

I followed the source of the official `@jubbio/core` 2.0.1 and `@jubbio/voice` 2.0.6 packages, and the tests run against local mock servers. On the real API, I've confirmed logging in, connecting to the gateway, registering a slash command and replying to it. **Channel messages, file uploads, server management and voice haven't been tried there yet**, so expect some rough edges.

## Install

```bash
cargo add jubbio-rs serde_json
cargo add tokio --features macros,rt-multi-thread
```

If you want voice, run `cargo add jubbio-rs --features voice` and read [Voice](#voice) first.

## Quick start

```rust
use jubbio_rs::{Client, CreateMessage};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client = Client::builder(std::env::var("JUBBIO_TOKEN")?).build()?;

    let payload = serde_json::to_value(CreateMessage::new("Hello from Rust!"))?;
    client.rest
        .create_message("GUILD_ID", "CHANNEL_ID", &payload)
        .await?;

    Ok(())
}
```

Keep the token in an environment variable, and keep it out of commits and bug reports.

## Listening for events

```rust
use jubbio_rs::{Client, Event, Intents};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client = Client::builder(std::env::var("JUBBIO_TOKEN")?).build()?;
    let mut gateway = client
        .gateway(Intents::GUILDS | Intents::GUILD_MESSAGES)
        .connect();

    while let Some(event) = gateway.next_event().await {
        match event?.parse()? {
            Event::Ready(ready) => println!("Connected to {} servers", ready.guilds.len()),
            Event::MessageCreate(message) => println!("{:?}", message.content),
            _ => {}
        }
    }
    Ok(())
}
```

Heartbeats and reconnects happen in the background. A reconnect starts a new session, so you'll miss whatever was sent while the bot was offline.

Jubbio has to approve your bot before it can use `GUILD_MEMBERS`, `GUILD_PRESENCES` or `MESSAGE_CONTENT`.

For complete bots, look at `examples/gateway_bot.rs`, which answers `/ping`, and `examples/ticket_bot.rs`, a support bot that opens private channels from a button. If you'd rather speak the protocol yourself, `GatewayConnection` is the bare WebSocket.

## Sending files

```rust
use jubbio_rs::{Client, FileUpload};
use serde_json::json;

async fn send_file(client: &Client) -> Result<(), Box<dyn std::error::Error>> {
    let file = FileUpload::new("report.txt", std::fs::read("report.txt")?)
        .content_type("text/plain");
    client
        .rest
        .create_message_with_files("GUILD_ID", "CHANNEL_ID", &json!({ "content": "Report" }), &[file])
        .await?;
    Ok(())
}
```

## Voice

Turn on the `voice` feature. The first build takes several minutes because it downloads and links LiveKit's native WebRTC library.

On Windows (MSVC) you also need the static C runtime. Cargo doesn't pick this setting up from dependencies, so copy it from `.cargo/config.toml` in this repository into your bot's project:

```toml
[target.'cfg(all(windows, target_env = "msvc"))']
rustflags = ["-C", "target-feature=+crt-static"]
```

The library's file paths also come close to Windows' 260-character limit (`MAX_PATH`). If the build says it can't find a header file, use a shorter target folder, such as `--target-dir C:\jt`.

To play something:

1. Call `gateway.sender().join_voice(...)`.
2. Wait for `Event::VoiceServerUpdate` and pass it to `VoiceConnection::connect`.
3. Give `play_pcm` 48 kHz stereo 16-bit PCM. `ffmpeg` can produce that from most audio files.

`examples/voice_bot.rs` does all of this for one file:

```bash
cargo run --features voice --example voice_bot -- song.mp3
```

## Checking your token

This only calls `GET /bot/users/@me`, so it won't send a message or change anything on a server. In PowerShell:

```powershell
$env:JUBBIO_TOKEN = "YOUR_BOT_TOKEN"
cargo run --example check_auth
```

Don't paste your token into chats, source files, screenshots or public repositories.

## Application ID

Slash commands need your application ID. Either pass it to the builder with `application_id("YOUR_APPLICATION_ID")`, or take it from the `READY` event like the example bots do:

```rust
client.rest.set_application_id(ready.application.id);
```

## Working on the library

```bash
cargo fmt --all
cargo check --all-targets
cargo test
```

One test is ignored by default because it connects to the real gateway. It doesn't send a token:

```bash
cargo test --test gateway -- --ignored
```

## License

MIT. See [LICENSE](LICENSE).
