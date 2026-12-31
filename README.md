# jubbio-rs

English | [Türkçe](README.tr.md)

An async Rust library for writing Jubbio bots.

This is a community project. It isn't made, sponsored or endorsed by Jubbio, and the Jubbio name and marks belong to their owners.

## What works

- **Messages:** send, edit, delete, bulk delete and list them, attach files, pin, and add reactions. Reactions need the `:shortcode:` form of an emoji.
- **DMs:** to a user, or to a DM channel you already have.
- **Slash commands:** add, list, replace and delete them, globally or per server. You need the application ID for these.
- **Commands:** write one function per slash command, button, menu or modal, and answer with `ctx.reply("Hi!")`.
- **Interactions:** reply, defer, edit, delete and follow up, with files if you want. There are helpers for reading command options, select menus and modals.
- **Server management:** channels and their permissions, roles, members, timeouts, kicks, bans, invites, webhooks and the audit log.
- **Gateway:** typed events, intents, heartbeats and automatic reconnects. Rarer events arrive as `Event::Other`.
- **Voice:** join a channel, play audio, leave. The player has a queue, pause, skip and volume. It's behind the `voice` feature.
- **Builders** for embeds, buttons, select menus, modals, text inputs and slash commands. They produce plain JSON.

If Jubbio rate-limits a request, the client waits and tries again, up to three times.

Models have typed fields for the common data, and anything else ends up in `extra`. There's also a small event registry, a channel-based collector and a permissions type.

Some things are missing. A dropped gateway connection can't be resumed, and the sharding module only plans shards; starting the processes is up to you.

### How well tested is it?

I followed the source of the official `@jubbio/core` 2.0.1 and `@jubbio/voice` 2.0.6 packages, and the tests run against local mock servers. On the real API, I've confirmed logging in, connecting to the gateway, registering a slash command and replying to it. **Channel messages, file uploads, server management, voice and the music player haven't been tried there yet**, so expect some rough edges.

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

## Slash commands and buttons

```rust
use jubbio_rs::{
    builders::SlashCommandBuilder,
    commands::{Commands, Context, HandlerResult},
    Client,
};

async fn ping(ctx: Context) -> HandlerResult {
    ctx.reply("Pong!").await?;
    Ok(())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client = Client::builder(std::env::var("JUBBIO_TOKEN")?).build()?;
    Commands::new()
        .command(SlashCommandBuilder::new("ping", "Replies with Pong!"), ping)
        .run(client, Some("GUILD_ID"))
        .await?;
    Ok(())
}
```

`run` connects, registers the commands and calls your functions. Pass `None` instead of a server ID to register them globally.

- `ctx.reply(...)` takes text, an embed or a `CreateMessage` with buttons. `ctx.reply_private(...)` shows the answer only to the user.
- If your code needs more than a moment, call `ctx.defer()` first and `ctx.reply(...)` when you're done.
- `ctx.show_modal(...)` opens a form, and `ctx.update(...)` changes the message a button is on.
- `.component("close", close)` handles a button or menu, `.modal("form", form)` a submitted form. A button with the ID `close:42` also goes to `close`, and `ctx.argument()` gives you the `42`.
- `Commands::with_state(...)` shares your own data, such as a database connection, with every function as `ctx.state`.

If your bot also needs other events, keep your own event loop and call `commands.register(...)` and `commands.dispatch(...)` from it. `examples/music_bot.rs` does that.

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

For complete bots, look at `examples/gateway_bot.rs`, which answers `/ping`, `examples/ticket_bot.rs`, a support bot that opens private channels from a button, and `examples/music_bot.rs`, which plays files in a voice channel. If you'd rather speak the protocol yourself, `GatewayConnection` is the bare WebSocket.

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

For more than one file, hand the connection to a `Player`. It plays its queue in the background:

```rust
let (player, mut events) = Player::new(voice);
player.add(Track::file("My song", "music/song.mp3"));
player.set_volume(0.5);
```

There's also `pause`, `resume`, `skip`, `stop`, `queue` and `now_playing`, and `events` tells you when a track starts, ends or fails. `Track::file` needs `ffmpeg` on the PATH. Don't pass it text that users typed, because `ffmpeg` would open any file or address they name.

`examples/music_bot.rs` plays the files in a `music` folder with `/play`, `/queue` and `/volume`:

```bash
cargo run --features voice --example music_bot
```

## Checking your token

This only calls `GET /bot/users/@me`, so it won't send a message or change anything on a server. In PowerShell:

```powershell
$env:JUBBIO_TOKEN = "YOUR_BOT_TOKEN"
cargo run --example check_auth
```

Don't paste your token into chats, source files, screenshots or public repositories.

## Application ID

Slash commands need your application ID. `Commands::run` finds it by itself. Otherwise, either pass it to the builder with `application_id("YOUR_APPLICATION_ID")`, or take it from the `READY` event like `examples/ticket_bot.rs` does:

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
