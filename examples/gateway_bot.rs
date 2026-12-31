//! Answers the `/ping` slash command.
//!
//! Set `JUBBIO_TOKEN`. Set `JUBBIO_GUILD_ID` too to add `/ping` to that server only.
use jubbio_rs::{
    builders::SlashCommandBuilder,
    commands::{Commands, Context, HandlerResult},
    Client,
};

async fn ping(ctx: Context) -> HandlerResult {
    ctx.reply("Pong!").await?;
    println!("Answered /ping");
    Ok(())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client = Client::builder(std::env::var("JUBBIO_TOKEN")?).build()?;
    let guild = std::env::var("JUBBIO_GUILD_ID").ok();

    let user = client.rest.current_user().await?;
    println!("Starting {:?}", user.username.unwrap_or_default());
    Commands::new()
        .command(SlashCommandBuilder::new("ping", "Replies with Pong!"), ping)
        .run(client, guild.as_deref())
        .await?;
    Ok(())
}
