//! Answers the `/ping` slash command.
//!
//! Set `JUBBIO_TOKEN`. Set `JUBBIO_GUILD_ID` too to add `/ping` to that server on
//! startup; the server's other commands are kept.
use jubbio_rs::{builders::SlashCommandBuilder, Client, Event, Intents, InteractionResponseType};
use serde_json::json;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut client = Client::builder(std::env::var("JUBBIO_TOKEN")?).build()?;
    let mut gateway = client.gateway(Intents::GUILDS).connect();

    while let Some(event) = gateway.next_event().await {
        match event?.parse()? {
            Event::Ready(ready) => {
                // Jubbio can leave the name out of `READY`.
                let user = client.rest.current_user().await?;
                println!("Connected as {:?}", user.username.unwrap_or_default());
                for guild in ready.guilds {
                    println!("Server: {:?} {:?}", guild.id, guild.name);
                }
                client.rest.set_application_id(ready.application.id);
                if let Ok(guild) = std::env::var("JUBBIO_GUILD_ID") {
                    let ping = SlashCommandBuilder::new("ping", "Replies with Pong!").build();
                    match client.rest.create_guild_command(&guild, &ping).await {
                        Ok(_) => println!("Registered /ping"),
                        Err(error) => eprintln!("Could not register /ping: {error}"),
                    }
                }
            }
            Event::InteractionCreate(interaction) if interaction.command_name() == Some("ping") => {
                let reply = json!({ "content": "Pong!" });
                let kind = InteractionResponseType::ChannelMessage;
                client
                    .rest
                    .create_interaction_response(&interaction, kind, Some(&reply))
                    .await?;
                println!("Answered /ping");
            }
            _ => {}
        }
    }
    Ok(())
}
