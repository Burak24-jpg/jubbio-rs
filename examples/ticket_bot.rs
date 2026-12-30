//! A small support-ticket bot: a panel with a button that opens a private channel.
//!
//! Set `JUBBIO_TOKEN` and `JUBBIO_GUILD_ID`, then use `/ticket-panel` in the channel
//! that should show the panel. Members with `JUBBIO_STAFF_ROLE_ID` (optional) see every
//! ticket. The bot needs the permissions to manage channels and roles.
use jubbio_rs::{
    builders::{action_row, ButtonBuilder, EmbedBuilder, SlashCommandBuilder},
    permissions::Permissions,
    Client, Event, Intents, Interaction, InteractionResponseType, PermissionOverwrite, Result,
    EPHEMERAL,
};
use serde_json::{json, Value};

struct Bot {
    client: Client,
    guild: String,
    staff_role: Option<String>,
    user_id: String,
}

#[tokio::main]
async fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let mut bot = Bot {
        client: Client::builder(std::env::var("JUBBIO_TOKEN")?).build()?,
        guild: std::env::var("JUBBIO_GUILD_ID")?,
        staff_role: std::env::var("JUBBIO_STAFF_ROLE_ID").ok(),
        user_id: String::new(),
    };
    let mut gateway = bot.client.gateway(Intents::GUILDS).connect();

    while let Some(event) = gateway.next_event().await {
        // An error from `event?` ends the bot: the token is wrong or the gateway gave up.
        let event = match event?.parse() {
            Ok(event) => event,
            Err(error) => {
                eprintln!("Skipped an unreadable event: {error}");
                continue;
            }
        };
        let result = match event {
            Event::Ready(ready) => {
                // Jubbio can leave user details out of `READY`.
                let user = bot.client.rest.current_user().await?;
                println!("Connected as {:?}", user.username.unwrap_or_default());
                bot.user_id = user.id.ok_or("Jubbio did not send the bot's user ID")?;
                bot.client.rest.set_application_id(ready.application.id);
                bot.register_command().await
            }
            Event::InteractionCreate(interaction)
                if interaction.guild_id.as_ref() == Some(&bot.guild) =>
            {
                bot.handle(&interaction).await
            }
            _ => Ok(()),
        };
        if let Err(error) = result {
            eprintln!("Error: {error}");
        }
    }
    Ok(())
}

impl Bot {
    async fn register_command(&self) -> Result<()> {
        let command = SlashCommandBuilder::new("ticket-panel", "Posts the ticket panel here")
            .default_member_permissions(Permissions::MANAGE_CHANNELS)
            .build();
        let rest = &self.client.rest;
        rest.create_guild_command(&self.guild, &command).await?;
        println!("Registered /ticket-panel");
        Ok(())
    }

    async fn handle(&self, interaction: &Interaction) -> Result<()> {
        if interaction.command_name() == Some("ticket-panel") {
            return self.post_panel(interaction).await;
        }
        match interaction.custom_id() {
            Some("ticket:open") => self.open_ticket(interaction).await,
            Some("ticket:close") => self.close_ticket(interaction).await,
            _ => Ok(()),
        }
    }

    async fn post_panel(&self, interaction: &Interaction) -> Result<()> {
        let member = interaction.member.as_ref();
        let allowed = member.is_some_and(|m| m.permissions().allows(Permissions::MANAGE_CHANNELS));
        if !allowed {
            let text = json!({ "content": "You need the Manage Channels permission.", "flags": EPHEMERAL });
            return self.reply(interaction, &text).await;
        }
        let embed = EmbedBuilder::new()
            .title("Support")
            .description("Open a ticket to talk to the team in a private channel.")
            .color(0x9b59b6)
            .build();
        let button = ButtonBuilder::new("ticket:open", "Open a ticket").build();
        let panel = json!({ "embeds": [embed], "components": [action_row(vec![button])] });
        self.reply(interaction, &panel).await
    }

    async fn open_ticket(&self, interaction: &Interaction) -> Result<()> {
        let rest = &self.client.rest;
        // Creating a channel can take longer than Jubbio waits for the first response.
        rest.defer_interaction(interaction, true).await?;

        let text = match self.create_ticket_channel(interaction).await {
            Ok(channel) => format!("Your ticket: <#{channel}>"),
            Err(error) => {
                eprintln!("Could not open a ticket: {error}");
                "The ticket could not be opened. Please tell an administrator.".to_owned()
            }
        };
        rest.edit_interaction_response(interaction, &json!({ "content": text }), true)
            .await
    }

    /// Returns the ID of the user's ticket channel, creating it if there is none.
    async fn create_ticket_channel(&self, interaction: &Interaction) -> Result<String> {
        let rest = &self.client.rest;
        let missing = |what: &str| jubbio_rs::Error::Configuration(format!("no {what} received"));
        let user = interaction.sender().and_then(|user| user.id.as_deref());
        let user = user.ok_or_else(|| missing("user ID"))?;

        let name = format!("ticket-{user}");
        let channels = rest.get_guild_channels(&self.guild).await?;
        let open = channels
            .into_iter()
            .find(|c| c.name.as_ref() == Some(&name));
        if let Some(id) = open.and_then(|channel| channel.id) {
            return Ok(id);
        }

        let access = Permissions::VIEW_CHANNEL
            | Permissions::SEND_MESSAGES
            | Permissions::READ_MESSAGE_HISTORY;
        // The bot comes first so it doesn't lock itself out.
        let mut overwrites = vec![
            PermissionOverwrite::member(&self.user_id).allow(access),
            PermissionOverwrite::role(&self.guild).deny(Permissions::VIEW_CHANNEL),
            PermissionOverwrite::member(user).allow(access),
        ];
        if let Some(role) = &self.staff_role {
            overwrites.push(PermissionOverwrite::role(role).allow(access));
        }

        let payload = json!({ "name": name, "permission_overwrites": overwrites });
        let channel = rest.create_channel(&self.guild, &payload).await?;
        let id = channel.id.ok_or_else(|| missing("channel ID"))?;

        if let Err(error) = self.prepare_ticket(&id, user, &overwrites).await {
            // Don't leave a ticket behind that other people might be able to read.
            rest.delete_channel(&self.guild, &id).await?;
            return Err(error);
        }
        Ok(id)
    }

    async fn prepare_ticket(
        &self,
        channel: &str,
        user: &str,
        overwrites: &[PermissionOverwrite],
    ) -> Result<()> {
        let rest = &self.client.rest;
        // Set them again one by one, so we notice if Jubbio rejects one.
        for overwrite in overwrites {
            rest.edit_channel_permissions(channel, overwrite).await?;
        }
        let close = ButtonBuilder::new("ticket:close", "Close").style(4).build();
        let welcome = json!({
            "content": format!("Hi <@{user}>, describe your problem and the team will help you."),
            "components": [action_row(vec![close])]
        });
        rest.create_message(&self.guild, channel, &welcome).await?;
        Ok(())
    }

    /// The close button exists only inside ticket channels.
    async fn close_ticket(&self, interaction: &Interaction) -> Result<()> {
        let Some(channel) = &interaction.channel_id else {
            return Ok(());
        };
        self.reply(interaction, &json!({ "content": "Closing the ticket…" }))
            .await?;
        self.client.rest.delete_channel(&self.guild, channel).await
    }

    async fn reply(&self, interaction: &Interaction, message: &Value) -> Result<()> {
        let kind = InteractionResponseType::ChannelMessage;
        let rest = &self.client.rest;
        rest.create_interaction_response(interaction, kind, Some(message))
            .await
    }
}
