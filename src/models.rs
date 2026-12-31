use std::collections::HashMap;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::{
    builders::{action_row, EmbedBuilder},
    permissions::Permissions,
};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Message {
    #[serde(default, deserialize_with = "optional_id")]
    pub id: Option<String>,
    pub content: Option<String>,
    #[serde(default, deserialize_with = "optional_id")]
    pub channel_id: Option<String>,
    #[serde(default, deserialize_with = "optional_id")]
    pub guild_id: Option<String>,
    pub author: Option<User>,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct User {
    #[serde(default, deserialize_with = "optional_id")]
    pub id: Option<String>,
    pub username: Option<String>,
    pub display_name: Option<String>,
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub bot: bool,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Guild {
    #[serde(default, deserialize_with = "optional_id")]
    pub id: Option<String>,
    pub name: Option<String>,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Channel {
    #[serde(default, deserialize_with = "optional_id")]
    pub id: Option<String>,
    pub name: Option<String>,
    /// 0 text, 1 DM, 2 voice, 4 category, 5 announcement, 13 stage, 15 forum.
    #[serde(rename = "type", default, deserialize_with = "channel_type")]
    pub channel_type: Option<u8>,
    #[serde(default, deserialize_with = "optional_id")]
    pub guild_id: Option<String>,
    pub topic: Option<String>,
    #[serde(default, deserialize_with = "optional_id")]
    pub category_id: Option<String>,
    #[serde(default, deserialize_with = "optional_id")]
    pub parent_id: Option<String>,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

impl Channel {
    /// The category's ID, which Jubbio sends as `category_id` or `parent_id`.
    pub fn category(&self) -> Option<&str> {
        self.category_id.as_deref().or(self.parent_id.as_deref())
    }
}

/// What one role or member may do in a channel, on top of their server permissions.
#[derive(Debug, Clone, Serialize)]
pub struct PermissionOverwrite {
    pub id: String,
    /// 0 role, 1 member.
    #[serde(rename = "type")]
    pub kind: u8,
    pub allow: Permissions,
    pub deny: Permissions,
}

impl PermissionOverwrite {
    /// For a role. The `@everyone` role has the same ID as the server.
    pub fn role(id: impl Into<String>) -> Self {
        Self::new(id.into(), 0)
    }

    pub fn member(id: impl Into<String>) -> Self {
        Self::new(id.into(), 1)
    }

    fn new(id: String, kind: u8) -> Self {
        Self {
            id,
            kind,
            allow: Permissions::default(),
            deny: Permissions::default(),
        }
    }

    pub fn allow(mut self, permissions: Permissions) -> Self {
        self.allow = permissions;
        self
    }

    pub fn deny(mut self, permissions: Permissions) -> Self {
        self.deny = permissions;
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Role {
    #[serde(default, deserialize_with = "optional_id")]
    pub id: Option<String>,
    pub name: Option<String>,
    /// Permission bits as a decimal number.
    #[serde(default, deserialize_with = "optional_id")]
    pub permissions: Option<String>,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

/// Data of the `READY` event.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Ready {
    pub user: User,
    pub application: Application,
    /// Servers the bot is in; details follow in `GUILD_CREATE` events.
    #[serde(default)]
    pub guilds: Vec<Guild>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Application {
    #[serde(deserialize_with = "id")]
    pub id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Member {
    #[serde(default, deserialize_with = "optional_id")]
    pub guild_id: Option<String>,
    pub user: Option<User>,
    pub nick: Option<String>,
    /// IDs of the member's roles.
    #[serde(default, deserialize_with = "role_ids")]
    pub roles: Vec<String>,
    /// Permission bits as a decimal number; not sent in every event.
    #[serde(default, deserialize_with = "optional_id")]
    pub permissions: Option<String>,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

impl Member {
    /// The member's permissions. Empty if Jubbio didn't send any.
    pub fn permissions(&self) -> Permissions {
        let bits = self.permissions.as_deref().and_then(|p| p.parse().ok());
        Permissions::from_bits(bits.unwrap_or(0))
    }
}

/// One page of `RestClient::get_members`.
#[derive(Debug, Clone, Deserialize)]
pub struct MemberPage {
    pub members: Vec<Member>,
    #[serde(default)]
    pub page_info: PageInfo,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct PageInfo {
    #[serde(default)]
    pub has_more: bool,
    #[serde(default, deserialize_with = "optional_id")]
    pub cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Ban {
    pub user: User,
    pub reason: Option<String>,
}

/// A reaction that was added or removed.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Reaction {
    #[serde(deserialize_with = "id")]
    pub message_id: String,
    #[serde(deserialize_with = "id")]
    pub user_id: String,
    #[serde(deserialize_with = "id")]
    pub channel_id: String,
    #[serde(default, deserialize_with = "optional_id")]
    pub guild_id: Option<String>,
    /// Unicode, `:name:` or `<:name:id>`.
    pub emoji: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoiceState {
    #[serde(default, deserialize_with = "optional_id")]
    pub guild_id: Option<String>,
    /// `None` when the user left the voice channel.
    #[serde(default, deserialize_with = "optional_id")]
    pub channel_id: Option<String>,
    #[serde(deserialize_with = "id")]
    pub user_id: String,
    #[serde(default)]
    pub self_mute: bool,
    #[serde(default)]
    pub self_deaf: bool,
}

/// LiveKit credentials for the voice channel the bot is joining.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoiceServer {
    #[serde(deserialize_with = "id")]
    pub guild_id: String,
    /// LiveKit server URL.
    pub endpoint: String,
    /// LiveKit access token. It's a secret, so don't log it.
    pub token: String,
}

/// A file to send with a message.
#[derive(Debug, Clone)]
pub struct FileUpload {
    pub name: String,
    pub data: Vec<u8>,
    /// MIME type, `application/octet-stream` by default.
    pub content_type: String,
}

impl FileUpload {
    pub fn new(name: impl Into<String>, data: impl Into<Vec<u8>>) -> Self {
        Self {
            name: name.into(),
            data: data.into(),
            content_type: "application/octet-stream".into(),
        }
    }

    pub fn content_type(mut self, value: impl Into<String>) -> Self {
        self.content_type = value.into();
        self
    }
}

/// An `INTERACTION_CREATE` event: a slash command, component click or modal submit.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Interaction {
    #[serde(deserialize_with = "id")]
    pub id: String,
    #[serde(deserialize_with = "id")]
    pub application_id: String,
    /// 2 command, 3 component, 4 autocomplete, 5 modal submit.
    #[serde(rename = "type")]
    pub kind: u8,
    /// Lets anyone who has it respond to this interaction, so don't log it.
    pub token: String,
    #[serde(default, deserialize_with = "optional_id")]
    pub guild_id: Option<String>,
    #[serde(default, deserialize_with = "optional_id")]
    pub channel_id: Option<String>,
    /// Command name and options, or the component's `custom_id` and values.
    #[serde(default)]
    pub data: Value,
    /// The user, when used outside a server. `Interaction::sender` works in both cases.
    pub user: Option<User>,
    /// The user as a member of the server.
    pub member: Option<Member>,
    /// The message that the clicked component is on.
    pub message: Option<Box<Message>>,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

impl Interaction {
    /// Who used the command or component.
    pub fn sender(&self) -> Option<&User> {
        let member = self.member.as_ref().and_then(|member| member.user.as_ref());
        member.or(self.user.as_ref())
    }

    pub fn command_name(&self) -> Option<&str> {
        self.data["name"].as_str()
    }

    /// Path of the used subcommand, such as `["group", "add"]`; empty if there is none.
    pub fn subcommand(&self) -> Vec<&str> {
        self.command_options().0
    }

    /// Value of a command option, also inside a subcommand.
    pub fn option(&self, name: &str) -> Option<&Value> {
        let option = self
            .command_options()
            .1
            .iter()
            .find(|o| o["name"] == name)?;
        option.get("value")
    }

    fn command_options(&self) -> (Vec<&str>, &[Value]) {
        let mut path = Vec::new();
        let mut options = options_of(&self.data);
        // 2 is a subcommand group, 1 a subcommand.
        while let Some(nested) = options
            .iter()
            .find(|option| option["type"] == 1 || option["type"] == 2)
        {
            path.extend(nested["name"].as_str());
            options = options_of(nested);
        }
        (path, options)
    }

    /// `custom_id` of the clicked component or submitted modal.
    pub fn custom_id(&self) -> Option<&str> {
        self.data["custom_id"].as_str()
    }

    /// Values chosen in a select menu.
    pub fn values(&self) -> Vec<&str> {
        let values = self.data["values"].as_array().into_iter().flatten();
        values.filter_map(Value::as_str).collect()
    }

    /// What the user typed in a modal's text input.
    pub fn modal_value(&self, custom_id: &str) -> Option<String> {
        let find = |rows: &Value| {
            let rows = rows.as_array().into_iter().flatten();
            let mut inputs =
                rows.flat_map(|row| row["components"].as_array().into_iter().flatten());
            let input = inputs.find(|input| input["custom_id"] == custom_id)?;
            input["value"].as_str().map(str::to_owned)
        };
        // Jubbio can also send the rows as a JSON string in `values`.
        find(&self.data["components"]).or_else(|| {
            let rows = self.data["values"][0].as_str()?;
            find(&serde_json::from_str(rows).ok()?)
        })
    }
}

fn options_of(command: &Value) -> &[Value] {
    command["options"].as_array().map_or(&[], Vec::as_slice)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum InteractionResponseType {
    Pong = 1,
    ChannelMessage = 4,
    DeferredChannelMessage = 5,
    DeferredUpdateMessage = 6,
    UpdateMessage = 7,
    AutocompleteResult = 8,
    Modal = 9,
}

/// Message flag: only the user who triggered the interaction sees the reply.
pub const EPHEMERAL: u32 = 1 << 6;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CreateMessage {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub embeds: Option<Vec<Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub components: Option<Vec<Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message_reference: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flags: Option<u32>,
}

impl CreateMessage {
    pub fn new(content: impl Into<String>) -> Self {
        Self {
            content: Some(content.into()),
            ..Default::default()
        }
    }

    pub fn embed(mut self, embed: EmbedBuilder) -> Self {
        self.embeds.get_or_insert_default().push(embed.build());
        self
    }

    /// Adds a row of up to five buttons, or of one select menu.
    pub fn row(mut self, components: Vec<Value>) -> Self {
        let row = action_row(components);
        self.components.get_or_insert_default().push(row);
        self
    }
}

impl From<&str> for CreateMessage {
    fn from(content: &str) -> Self {
        Self::new(content)
    }
}

impl From<String> for CreateMessage {
    fn from(content: String) -> Self {
        Self::new(content)
    }
}

impl From<EmbedBuilder> for CreateMessage {
    fn from(embed: EmbedBuilder) -> Self {
        Self::default().embed(embed)
    }
}

/// Jubbio sends IDs both as strings and as numbers.
#[derive(Deserialize)]
#[serde(untagged)]
enum RawId {
    Text(String),
    Number(u64),
}

impl From<RawId> for String {
    fn from(id: RawId) -> Self {
        match id {
            RawId::Text(text) => text,
            RawId::Number(number) => number.to_string(),
        }
    }
}

fn id<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    RawId::deserialize(deserializer).map(String::from)
}

fn optional_id<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    let id = Option::<RawId>::deserialize(deserializer)?.map(String::from);
    Ok(id.filter(|id| !id.is_empty()))
}

/// Accepts role IDs and whole role objects.
fn role_ids<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum RawRole {
        Id(RawId),
        Role { id: RawId },
    }
    let roles = Option::<Vec<RawRole>>::deserialize(deserializer)?.unwrap_or_default();
    let ids = roles.into_iter().map(|role| match role {
        RawRole::Id(id) | RawRole::Role { id } => id.into(),
    });
    Ok(ids.collect())
}

/// Accepts a type's number or name; an unknown name becomes `None`.
fn channel_type<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<u8>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum RawType {
        Number(u8),
        Name(String),
    }
    Ok(match Option::<RawType>::deserialize(deserializer)? {
        Some(RawType::Number(number)) => Some(number),
        Some(RawType::Name(name)) => match name.as_str() {
            "text" => Some(0),
            "dm" => Some(1),
            "voice" => Some(2),
            "category" => Some(4),
            "announcement" => Some(5),
            "stage" => Some(13),
            "forum" => Some(15),
            _ => None,
        },
        None => None,
    })
}
