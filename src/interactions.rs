//! Interaction responses and slash-command registration.

use reqwest::Method;
use serde_json::{json, Value};

use crate::{
    messages::{form_body, messages_path, not_an_object, with_field},
    rest::{seg, RestClient},
    FileUpload, Interaction, InteractionResponseType, Result, EPHEMERAL,
};

impl RestClient {
    /// Sends the initial response to an interaction.
    pub async fn create_interaction_response(
        &self,
        interaction: &Interaction,
        kind: InteractionResponseType,
        data: Option<&Value>,
    ) -> Result<()> {
        let path = format!(
            "/interactions/{}/{}/callback",
            seg(&interaction.id),
            seg(&interaction.token)
        );
        let mut body = json!({ "type": kind as u8 });
        if let Some(data) = data {
            body["data"] = data.clone();
        }
        self.request_empty(Method::POST, &path, Some(&body)).await
    }

    /// Buys time: acknowledges the interaction so you can answer it later with
    /// `edit_interaction_response`.
    pub async fn defer_interaction(
        &self,
        interaction: &Interaction,
        ephemeral: bool,
    ) -> Result<()> {
        let kind = InteractionResponseType::DeferredChannelMessage;
        let data = ephemeral.then(|| json!({ "flags": EPHEMERAL }));
        self.create_interaction_response(interaction, kind, data.as_ref())
            .await
    }

    /// Replaces the initial response. `ephemeral` must match the initial response.
    pub async fn edit_interaction_response(
        &self,
        interaction: &Interaction,
        payload: &Value,
        ephemeral: bool,
    ) -> Result<()> {
        let mut body = payload.clone();
        let fields = body.as_object_mut().ok_or_else(not_an_object)?;

        if ephemeral {
            let flags = fields.get("flags").and_then(Value::as_u64).unwrap_or(0);
            fields.insert("flags".into(), (flags | u64::from(EPHEMERAL)).into());
        } else if let (Some(guild), Some(channel)) =
            (&interaction.guild_id, &interaction.channel_id)
        {
            // As in the official SDK: a public deferred response has no message to edit
            // yet, so Jubbio matches a new channel message by its interaction ID.
            fields.insert("interaction_id".into(), interaction.id.as_str().into());
            let path = messages_path(guild, channel);
            return self.request_empty(Method::POST, &path, Some(&body)).await;
        }

        self.request_empty(Method::PATCH, &original_path(interaction), Some(&body))
            .await
    }

    /// Answers a publicly deferred interaction with files. The initial response itself
    /// cannot carry files, so call `defer_interaction` first.
    pub async fn edit_interaction_response_with_files(
        &self,
        interaction: &Interaction,
        payload: &Value,
        files: &[FileUpload],
    ) -> Result<()> {
        // As in the official SDK: outside a guild only a follow-up can carry files.
        let (Some(guild), Some(channel)) = (&interaction.guild_id, &interaction.channel_id) else {
            return self
                .create_followup_with_files(interaction, payload, files)
                .await;
        };
        let payload = with_field(payload, "interaction_id", &interaction.id)?;
        self.create_message_with_files(guild, channel, &payload, files)
            .await?;
        Ok(())
    }

    pub async fn delete_interaction_response(&self, interaction: &Interaction) -> Result<()> {
        self.delete(&original_path(interaction)).await
    }

    /// Sends another message after the initial response.
    pub async fn create_followup(&self, interaction: &Interaction, payload: &Value) -> Result<()> {
        self.request_empty(Method::POST, &webhook_path(interaction), Some(payload))
            .await
    }

    /// Sends another message with files after the initial response.
    pub async fn create_followup_with_files(
        &self,
        interaction: &Interaction,
        payload: &Value,
        files: &[FileUpload],
    ) -> Result<()> {
        let form = |req| form_body(req, payload, files, |index| format!("files[{index}]"));
        self.send_empty(Method::POST, &webhook_path(interaction), form)
            .await
    }

    pub async fn get_global_commands(&self) -> Result<Value> {
        self.get(&self.commands_path(None)?).await
    }

    /// Adds one global command and keeps the others.
    pub async fn create_global_command(&self, command: &Value) -> Result<Value> {
        self.post(&self.commands_path(None)?, command).await
    }

    /// Replaces all global commands with these.
    pub async fn register_global_commands(&self, commands: &Value) -> Result<Value> {
        let path = self.commands_path(None)?;
        self.request(Method::PUT, &path, Some(commands)).await
    }

    pub async fn delete_global_command(&self, command: &str) -> Result<()> {
        let path = self.commands_path(None)?;
        self.delete(&format!("{path}/{}", seg(command))).await
    }

    pub async fn get_guild_commands(&self, guild: &str) -> Result<Value> {
        self.get(&self.commands_path(Some(guild))?).await
    }

    /// Adds one command to a server and keeps its other commands.
    pub async fn create_guild_command(&self, guild: &str, command: &Value) -> Result<Value> {
        self.post(&self.commands_path(Some(guild))?, command).await
    }

    /// Replaces all of a server's commands with these.
    pub async fn register_guild_commands(&self, guild: &str, commands: &Value) -> Result<Value> {
        let path = self.commands_path(Some(guild))?;
        self.request(Method::PUT, &path, Some(commands)).await
    }

    pub async fn delete_guild_command(&self, guild: &str, command: &str) -> Result<()> {
        let path = self.commands_path(Some(guild))?;
        self.delete(&format!("{path}/{}", seg(command))).await
    }

    fn commands_path(&self, guild: Option<&str>) -> Result<String> {
        let app = seg(self.application_id()?);
        Ok(match guild {
            Some(guild) => format!("/applications/{app}/guilds/{}/commands", seg(guild)),
            None => format!("/applications/{app}/commands"),
        })
    }
}

fn webhook_path(interaction: &Interaction) -> String {
    format!(
        "/interactions/webhooks/{}/{}",
        seg(&interaction.application_id),
        seg(&interaction.token)
    )
}

fn original_path(interaction: &Interaction) -> String {
    webhook_path(interaction) + "/messages/@original"
}
