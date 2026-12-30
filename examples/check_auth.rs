//! Checks the bot token with a read-only request.
use jubbio_rs::Client;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client = Client::builder(std::env::var("JUBBIO_TOKEN")?).build()?;
    let user = client.rest.current_user().await?;
    println!("Authenticated as {:?}", user.username.unwrap_or_default());
    Ok(())
}
