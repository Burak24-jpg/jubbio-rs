//! Joins a voice channel, plays one audio file and leaves. Needs `ffmpeg` on the PATH.
//!
//! Set `JUBBIO_TOKEN`, `JUBBIO_GUILD_ID` and `JUBBIO_VOICE_CHANNEL_ID`, then run
//! `cargo run --features voice --example voice_bot -- song.mp3`.
use std::process::Stdio;

use jubbio_rs::{voice::VoiceConnection, Client, Event, Intents, VoiceOptions};
use tokio::process::Command;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::args().nth(1).ok_or("pass an audio file")?;
    let guild = std::env::var("JUBBIO_GUILD_ID")?;
    let channel = std::env::var("JUBBIO_VOICE_CHANNEL_ID")?;
    let client = Client::builder(std::env::var("JUBBIO_TOKEN")?).build()?;

    let intents = Intents::GUILDS | Intents::GUILD_VOICE_STATES;
    let mut gateway = client.gateway(intents).connect();
    let sender = gateway.sender();
    sender.join_voice(&guild, &channel, VoiceOptions::default())?;

    while let Some(event) = gateway.next_event().await {
        let Event::VoiceServerUpdate(server) = event?.parse()? else {
            continue;
        };
        let voice = VoiceConnection::connect(&server).await?;
        println!("Playing {file}");
        let mut ffmpeg = Command::new("ffmpeg")
            .args(["-loglevel", "error", "-i", &file])
            .args(["-vn", "-f", "s16le", "-ar", "48000", "-ac", "2", "pipe:1"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        voice.play_pcm(ffmpeg.stdout.take().unwrap()).await?;
        voice.close().await?;
        sender.leave_voice(&guild)?;
        // Give the gateway task a moment to send the leave command.
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        break;
    }
    Ok(())
}
