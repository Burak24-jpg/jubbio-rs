use jubbio_rs::{Client, CreateMessage};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let token = std::env::var("JUBBIO_TOKEN")?;
    let guild = std::env::var("JUBBIO_GUILD_ID")?;
    let channel = std::env::var("JUBBIO_CHANNEL_ID")?;

    let client = Client::builder(token).build()?;
    let payload = serde_json::to_value(CreateMessage::new("Hello from jubbio-rs!"))?;
    let sent = client
        .rest
        .create_message(&guild, &channel, &payload)
        .await?;
    println!("Message ID: {:?}", sent.id);
    Ok(())
}
