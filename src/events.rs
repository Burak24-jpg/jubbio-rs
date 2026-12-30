use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    Channel, Guild, Interaction, Member, Message, Reaction, Ready, Result, VoiceServer, VoiceState,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GatewayEvent {
    pub name: String,
    pub data: Value,
}

/// A gateway event with typed data. Anything not listed here arrives as `Other`.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum Event {
    Ready(Ready),
    GuildCreate(Guild),
    GuildUpdate(Guild),
    GuildDelete(Guild),
    ChannelCreate(Channel),
    ChannelUpdate(Channel),
    ChannelDelete(Channel),
    MemberAdd(Member),
    MemberUpdate(Member),
    MemberRemove(Member),
    MessageCreate(Message),
    MessageUpdate(Message),
    ReactionAdd(Reaction),
    ReactionRemove(Reaction),
    InteractionCreate(Box<Interaction>),
    VoiceStateUpdate(VoiceState),
    VoiceServerUpdate(VoiceServer),
    Other(GatewayEvent),
}

impl GatewayEvent {
    /// Converts the event to its typed form.
    pub fn parse(mut self) -> Result<Event> {
        use serde_json::from_value;

        // Jubbio can send the author's ID next to the author instead of inside it.
        if self.name.starts_with("MESSAGE_") {
            let user_id = self.data["user_id"].clone();
            if let Some(author) = self.data.get_mut("author").and_then(Value::as_object_mut) {
                author.entry("id").or_insert(user_id);
            }
        }

        let data = self.data;
        Ok(match self.name.as_str() {
            "READY" => Event::Ready(from_value(data)?),
            "GUILD_CREATE" => Event::GuildCreate(from_value(data)?),
            "GUILD_UPDATE" => Event::GuildUpdate(from_value(data)?),
            "GUILD_DELETE" => Event::GuildDelete(from_value(data)?),
            "CHANNEL_CREATE" => Event::ChannelCreate(from_value(data)?),
            "CHANNEL_UPDATE" => Event::ChannelUpdate(from_value(data)?),
            "CHANNEL_DELETE" => Event::ChannelDelete(from_value(data)?),
            "GUILD_MEMBER_ADD" => Event::MemberAdd(from_value(data)?),
            "GUILD_MEMBER_UPDATE" => Event::MemberUpdate(from_value(data)?),
            "GUILD_MEMBER_REMOVE" => Event::MemberRemove(from_value(data)?),
            "MESSAGE_CREATE" => Event::MessageCreate(from_value(data)?),
            "MESSAGE_UPDATE" => Event::MessageUpdate(from_value(data)?),
            "MESSAGE_REACTION_ADD" => Event::ReactionAdd(from_value(data)?),
            "MESSAGE_REACTION_REMOVE" => Event::ReactionRemove(from_value(data)?),
            "INTERACTION_CREATE" => Event::InteractionCreate(from_value(data)?),
            "VOICE_STATE_UPDATE" => Event::VoiceStateUpdate(from_value(data)?),
            "VOICE_SERVER_UPDATE" => Event::VoiceServerUpdate(from_value(data)?),
            _ => Event::Other(GatewayEvent {
                name: self.name,
                data,
            }),
        })
    }
}

pub type EventHandler = Box<dyn Fn(GatewayEvent) + Send + Sync + 'static>;

/// A small event registry. Handlers run synchronously, so spawn a task for async work.
#[derive(Default)]
pub struct EventEmitter {
    handlers: HashMap<String, Vec<EventHandler>>,
}

impl EventEmitter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn on<F>(&mut self, event: impl Into<String>, handler: F)
    where
        F: Fn(GatewayEvent) + Send + Sync + 'static,
    {
        self.handlers
            .entry(event.into())
            .or_default()
            .push(Box::new(handler));
    }

    pub fn emit(&self, event: GatewayEvent) {
        if let Some(list) = self.handlers.get(&event.name) {
            for handler in list {
                handler(event.clone());
            }
        }
    }
}
