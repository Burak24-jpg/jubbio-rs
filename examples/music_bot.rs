//! Plays the files in the `music` folder in a voice channel. Needs `ffmpeg` on the PATH.
//!
//! Set `JUBBIO_TOKEN`, `JUBBIO_GUILD_ID` and `JUBBIO_VOICE_CHANNEL_ID`, then run
//! `cargo run --features voice --example music_bot`.
use std::sync::{Arc, Mutex};

use jubbio_rs::{
    builders::{ButtonBuilder, EmbedBuilder, OptionType, SlashCommandBuilder},
    commands::{Commands, Context, HandlerResult},
    voice::{Player, PlayerEvent, Track, VoiceConnection},
    Client, CreateMessage, Event, Intents, VoiceOptions,
};

const FOLDER: &str = "music";

/// The player, once the bot is in the voice channel.
type Music = Arc<Mutex<Option<Arc<Player>>>>;

fn player(ctx: &Context<Music>) -> Result<Arc<Player>, &'static str> {
    let player = ctx.state.lock().unwrap().clone();
    player.ok_or("the bot is not in the voice channel")
}

fn songs() -> std::io::Result<Vec<String>> {
    let files = std::fs::read_dir(FOLDER)?;
    let names = files.filter_map(|file| file.ok()?.file_name().into_string().ok());
    Ok(names.collect())
}

async fn play(ctx: Context<Music>) -> HandlerResult {
    let player = player(&ctx)?;
    let wanted = ctx.text("song").unwrap_or_default().to_lowercase();
    // Only names from the folder reach ffmpeg, never the user's own text.
    let song = songs()?
        .into_iter()
        .find(|name| name.to_lowercase().contains(&wanted));
    let Some(song) = song else {
        ctx.reply_private("I don't have that song.").await?;
        return Ok(());
    };
    player.add(Track::file(&song, format!("{FOLDER}/{song}")));
    ctx.reply(format!("Added {song}")).await?;
    Ok(())
}

async fn queue(ctx: Context<Music>) -> HandlerResult {
    let player = player(&ctx)?;
    let playing = player.now_playing().unwrap_or_else(|| "Nothing".to_owned());
    let mut embed = EmbedBuilder::new()
        .title("Now playing")
        .description(playing);
    let next: Vec<String> = player.queue().into_iter().take(10).collect();
    if !next.is_empty() {
        embed = embed.field("Up next", next.join("\n"), false);
    }
    let buttons = vec![
        ButtonBuilder::new("music:pause", "Pause / resume").build(),
        ButtonBuilder::new("music:skip", "Skip").style(2).build(),
        ButtonBuilder::new("music:stop", "Stop").style(4).build(),
    ];
    ctx.reply(CreateMessage::from(embed).row(buttons)).await?;
    Ok(())
}

/// Handles all three buttons; the part after `music:` says which one it was.
async fn button(ctx: Context<Music>) -> HandlerResult {
    let player = player(&ctx)?;
    let text = match ctx.argument() {
        Some("pause") if player.is_paused() => {
            player.resume();
            "Playing again."
        }
        Some("pause") => {
            player.pause();
            "Paused."
        }
        Some("skip") if player.skip().is_some() => "Skipped.",
        Some("skip") => "Nothing is playing.",
        Some("stop") => {
            player.stop();
            "Stopped."
        }
        _ => return Ok(()),
    };
    ctx.reply_private(text).await?;
    Ok(())
}

async fn volume(ctx: Context<Music>) -> HandlerResult {
    let percent = ctx.integer("percent").unwrap_or(100).clamp(0, 200);
    player(&ctx)?.set_volume(percent as f32 / 100.0);
    ctx.reply(format!("Volume: {percent}%")).await?;
    Ok(())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let guild = std::env::var("JUBBIO_GUILD_ID")?;
    let channel = std::env::var("JUBBIO_VOICE_CHANNEL_ID")?;
    let mut client = Client::builder(std::env::var("JUBBIO_TOKEN")?).build()?;
    println!("Found {} songs", songs()?.len());

    let play_command = SlashCommandBuilder::new("play", "Adds a song to the queue").option(
        OptionType::String,
        "song",
        "Part of the file name",
        true,
    );
    let volume_command = SlashCommandBuilder::new("volume", "Changes the volume").option(
        OptionType::Integer,
        "percent",
        "0 to 200",
        true,
    );
    let music = Music::default();
    let commands = Arc::new(
        Commands::with_state(music.clone())
            .command(play_command, play)
            .command(SlashCommandBuilder::new("queue", "Shows the queue"), queue)
            .command(volume_command, volume)
            .component("music", button),
    );

    // This bot also needs voice events, so it has its own loop instead of `run`.
    let intents = Intents::GUILDS | Intents::GUILD_VOICE_STATES;
    let mut gateway = client.gateway(intents).connect();
    let sender = gateway.sender();

    while let Some(event) = gateway.next_event().await {
        match event?.parse()? {
            Event::Ready(ready) => {
                client.rest.set_application_id(ready.application.id);
                commands.register(&client.rest, Some(&guild)).await?;
                sender.join_voice(&guild, &channel, VoiceOptions::default())?;
            }
            Event::VoiceServerUpdate(server) if server.guild_id == guild => {
                let voice = VoiceConnection::connect(&server).await?;
                let (player, mut events) = Player::new(voice);
                *music.lock().unwrap() = Some(Arc::new(player));
                println!("Joined the voice channel");
                tokio::spawn(async move {
                    while let Some(event) = events.recv().await {
                        match event {
                            PlayerEvent::Started(title) => println!("Playing {title}"),
                            PlayerEvent::Finished(_) => {}
                            problem => eprintln!("{problem:?}"),
                        }
                    }
                });
            }
            Event::InteractionCreate(interaction) => {
                let (commands, rest) = (commands.clone(), client.rest.clone());
                tokio::spawn(async move { commands.dispatch(&rest, *interaction).await });
            }
            _ => {}
        }
    }
    Ok(())
}
