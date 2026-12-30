//! Channel messages, reactions, pins and DMs.

use reqwest::{
    multipart::{Form, Part},
    Method, RequestBuilder,
};
use serde::Deserialize;
use serde_json::{json, Value};
use url::form_urlencoded;

use crate::{
    rest::{guild_path, seg, RestClient},
    Error, FileUpload, Message, Result,
};

impl RestClient {
    /// Sends a message to a guild channel.
    pub async fn create_message(
        &self,
        guild: &str,
        channel: &str,
        payload: &Value,
    ) -> Result<Message> {
        self.post(&messages_path(guild, channel), payload).await
    }

    /// Sends a message with files to a guild channel.
    pub async fn create_message_with_files(
        &self,
        guild: &str,
        channel: &str,
        payload: &Value,
        files: &[FileUpload],
    ) -> Result<Message> {
        self.post_files(&messages_path(guild, channel), payload, files)
            .await
    }

    pub async fn edit_message(
        &self,
        guild: &str,
        channel: &str,
        message: &str,
        payload: &Value,
    ) -> Result<Message> {
        let path = guild_path(guild, &["channels", channel, "messages", message]);
        self.patch(&path, payload).await
    }

    pub async fn delete_message(&self, guild: &str, channel: &str, message: &str) -> Result<()> {
        let path = guild_path(guild, &["channels", channel, "messages", message]);
        self.delete(&path).await
    }

    pub async fn bulk_delete_messages(
        &self,
        guild: &str,
        channel: &str,
        ids: &[String],
    ) -> Result<()> {
        let path = guild_path(guild, &["channels", channel, "messages", "bulk-delete"]);
        let body = json!({ "messages": ids });
        self.request_empty(Method::POST, &path, Some(&body)).await
    }

    /// Gets channel messages. `query` may be `limit=50&before=123` or
    /// `?limit=50&before=123`; parameters are re-encoded safely.
    pub async fn get_messages(
        &self,
        guild: &str,
        channel: &str,
        query: Option<&str>,
    ) -> Result<Vec<Message>> {
        #[derive(Deserialize)]
        struct Page {
            #[serde(default)]
            messages: Vec<Message>,
        }

        let mut path = messages_path(guild, channel);
        let query = query.unwrap_or_default().trim_start_matches('?');
        let query = form_urlencoded::Serializer::new(String::new())
            .extend_pairs(form_urlencoded::parse(query.as_bytes()))
            .finish();
        if !query.is_empty() {
            path = format!("{path}?{query}");
        }

        let page: Page = self.get(&path).await?;
        Ok(page.messages)
    }

    /// `emoji` is `:shortcode:` or `<:name:id>`. The official SDK converts Unicode emoji
    /// to shortcodes before sending them; this method does not.
    pub async fn add_reaction(
        &self,
        guild: &str,
        channel: &str,
        message: &str,
        emoji: &str,
    ) -> Result<()> {
        self.put(&reaction_path(guild, channel, message, emoji))
            .await
    }

    /// Removes the bot's own reaction. `emoji` is written as in `add_reaction`.
    pub async fn remove_reaction(
        &self,
        guild: &str,
        channel: &str,
        message: &str,
        emoji: &str,
    ) -> Result<()> {
        self.delete(&reaction_path(guild, channel, message, emoji))
            .await
    }

    pub async fn get_pinned_messages(&self, guild: &str, channel: &str) -> Result<Vec<Message>> {
        self.get(&guild_path(guild, &["channels", channel, "pins"]))
            .await
    }

    pub async fn pin_message(&self, guild: &str, channel: &str, message: &str) -> Result<()> {
        self.put(&guild_path(guild, &["channels", channel, "pins", message]))
            .await
    }

    pub async fn unpin_message(&self, guild: &str, channel: &str, message: &str) -> Result<()> {
        self.delete(&guild_path(guild, &["channels", channel, "pins", message]))
            .await
    }

    /// Sends a DM to a user.
    pub async fn create_dm_message(&self, user: &str, payload: &Value) -> Result<Message> {
        let payload = with_field(payload, "recipient_user_id", user)?;
        self.post("/bot/dm", &payload).await
    }

    /// Sends a DM with files directly to a user.
    pub async fn create_dm_message_with_files(
        &self,
        user: &str,
        payload: &Value,
        files: &[FileUpload],
    ) -> Result<Message> {
        let payload = with_field(payload, "recipient_user_id", user)?;
        self.post_files("/bot/dm", &payload, files).await
    }

    /// Sends a DM to an existing DM channel.
    pub async fn create_dm_message_to_channel(
        &self,
        channel: &str,
        payload: &Value,
    ) -> Result<Message> {
        self.post(&format!("/bot/dm/{}", seg(channel)), payload)
            .await
    }

    /// Sends a DM with files to an existing DM channel.
    pub async fn create_dm_message_to_channel_with_files(
        &self,
        channel: &str,
        payload: &Value,
        files: &[FileUpload],
    ) -> Result<Message> {
        self.post_files(&format!("/bot/dm/{}", seg(channel)), payload, files)
            .await
    }

    /// Always fails, and is only here for compatibility. Jubbio's bot SDK has no way to
    /// create a DM channel by itself; it sends DMs straight to `/bot/dm`.
    pub async fn create_dm(&self, _user: &str) -> Result<Value> {
        Err(Error::Unsupported(
            "creating a DM channel separately; use create_dm_message instead",
        ))
    }

    async fn post_files(
        &self,
        path: &str,
        payload: &Value,
        files: &[FileUpload],
    ) -> Result<Message> {
        let form = |req| form_body(req, payload, files, |_| "files".into());
        Self::decode(self.send(Method::POST, path, form).await?).await
    }
}

pub(crate) fn messages_path(guild: &str, channel: &str) -> String {
    guild_path(guild, &["channels", channel, "messages"])
}

fn reaction_path(guild: &str, channel: &str, message: &str, emoji: &str) -> String {
    let rest = ["channels", channel, "messages", message, "reactions", emoji];
    // Added by hand because `seg` would escape the `@`.
    guild_path(guild, &rest) + "/@me"
}

/// Copies a message payload and sets one more field on it.
pub(crate) fn with_field(payload: &Value, name: &str, value: &str) -> Result<Value> {
    let mut payload = payload.clone();
    payload
        .as_object_mut()
        .ok_or_else(not_an_object)?
        .insert(name.to_owned(), value.into());
    Ok(payload)
}

/// Encodes a message payload and files as the multipart form Jubbio expects: plain
/// text for strings, JSON for everything else.
pub(crate) fn form_body(
    req: RequestBuilder,
    payload: &Value,
    files: &[FileUpload],
    file_field: impl Fn(usize) -> String,
) -> Result<RequestBuilder> {
    let mut form = Form::new();

    for (name, value) in payload.as_object().ok_or_else(not_an_object)? {
        // Forms name the replied-to message directly.
        if name == "message_reference" && !value.is_null() {
            let id = value["message_id"].as_str().ok_or_else(|| {
                Error::Configuration("message_reference needs a string message_id".into())
            })?;
            form = form.text("reply_to_id", id.to_owned());
            continue;
        }
        form = match value {
            Value::Null => form,
            Value::String(text) => form.text(name.clone(), text.clone()),
            other => form.text(name.clone(), other.to_string()),
        };
    }

    for (index, file) in files.iter().enumerate() {
        let part = Part::bytes(file.data.clone())
            .file_name(file.name.clone())
            .mime_str(&file.content_type)?;
        form = form.part(file_field(index), part);
    }
    Ok(req.multipart(form))
}

pub(crate) fn not_an_object() -> Error {
    Error::Configuration("message payload must be a JSON object".into())
}
