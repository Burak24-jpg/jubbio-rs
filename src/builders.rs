use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::permissions::Permissions;

/// A row of up to five buttons, or of one select menu or text input.
pub fn action_row(components: Vec<Value>) -> Value {
    json!({ "type": 1, "components": components })
}

/// Appends to a JSON list, starting one if there is none yet.
fn push(list: &mut Value, item: Value) {
    match list {
        Value::Array(items) => items.push(item),
        _ => *list = json!([item]),
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EmbedBuilder {
    data: Value,
}

impl EmbedBuilder {
    pub fn new() -> Self {
        Self { data: json!({}) }
    }

    pub fn title(mut self, value: impl Into<String>) -> Self {
        self.data["title"] = json!(value.into());
        self
    }

    pub fn description(mut self, value: impl Into<String>) -> Self {
        self.data["description"] = json!(value.into());
        self
    }

    pub fn url(mut self, value: impl Into<String>) -> Self {
        self.data["url"] = json!(value.into());
        self
    }

    pub fn color(mut self, value: u32) -> Self {
        self.data["color"] = json!(value);
        self
    }

    pub fn footer(mut self, text: impl Into<String>) -> Self {
        self.data["footer"] = json!({ "text": text.into() });
        self
    }

    pub fn author(mut self, name: impl Into<String>) -> Self {
        self.data["author"] = json!({ "name": name.into() });
        self
    }

    pub fn image(mut self, url: impl Into<String>) -> Self {
        self.data["image"] = json!({ "url": url.into() });
        self
    }

    pub fn thumbnail(mut self, url: impl Into<String>) -> Self {
        self.data["thumbnail"] = json!({ "url": url.into() });
        self
    }

    /// ISO 8601 time, such as `2026-01-31T12:00:00Z`.
    pub fn timestamp(mut self, value: impl Into<String>) -> Self {
        self.data["timestamp"] = json!(value.into());
        self
    }

    pub fn field(
        mut self,
        name: impl Into<String>,
        value: impl Into<String>,
        inline: bool,
    ) -> Self {
        let field = json!({ "name": name.into(), "value": value.into(), "inline": inline });
        push(&mut self.data["fields"], field);
        self
    }

    pub fn build(self) -> Value {
        self.data
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ButtonBuilder {
    data: Value,
}

impl ButtonBuilder {
    pub fn new(custom_id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            data: json!({
                "type": 2,
                "style": 1,
                "custom_id": custom_id.into(),
                "label": label.into(),
            }),
        }
    }

    /// A button that opens a URL and causes no interaction.
    pub fn link(url: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            data: json!({
                "type": 2,
                "style": 5,
                "url": url.into(),
                "label": label.into(),
            }),
        }
    }

    /// 1 primary, 2 secondary, 3 success, 4 danger.
    pub fn style(mut self, style: u8) -> Self {
        self.data["style"] = json!(style);
        self
    }

    /// A Unicode emoji in front of the label.
    pub fn emoji(mut self, emoji: impl Into<String>) -> Self {
        self.data["emoji"] = json!({ "name": emoji.into() });
        self
    }

    pub fn disabled(mut self, value: bool) -> Self {
        self.data["disabled"] = json!(value);
        self
    }

    pub fn build(self) -> Value {
        self.data
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SelectOption {
    pub label: String,
    pub value: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

impl SelectOption {
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            description: None,
        }
    }

    pub fn description(mut self, value: impl Into<String>) -> Self {
        self.description = Some(value.into());
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SelectMenuBuilder {
    data: Value,
}

impl SelectMenuBuilder {
    pub fn new(custom_id: impl Into<String>, options: Vec<SelectOption>) -> Self {
        Self {
            data: json!({
                "type": 3,
                "custom_id": custom_id.into(),
                "options": options,
            }),
        }
    }

    pub fn placeholder(mut self, value: impl Into<String>) -> Self {
        self.data["placeholder"] = json!(value.into());
        self
    }

    /// How many options the user must and may choose.
    pub fn choices(mut self, min: u8, max: u8) -> Self {
        self.data["min_values"] = json!(min);
        self.data["max_values"] = json!(max);
        self
    }

    pub fn build(self) -> Value {
        self.data
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModalBuilder {
    data: Value,
}

impl ModalBuilder {
    pub fn new(custom_id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            data: json!({
                "custom_id": custom_id.into(),
                "title": title.into(),
                "components": [],
            }),
        }
    }

    /// Adds a text input in its own row.
    pub fn input(self, input: TextInputBuilder) -> Self {
        self.component(action_row(vec![input.build()]))
    }

    /// Adds an action row.
    pub fn component(mut self, component: Value) -> Self {
        push(&mut self.data["components"], component);
        self
    }

    pub fn build(self) -> Value {
        self.data
    }
}

/// A text field in a modal. Read it with `Interaction::modal_value`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextInputBuilder {
    data: Value,
}

impl TextInputBuilder {
    pub fn new(custom_id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            data: json!({
                "type": 4,
                "custom_id": custom_id.into(),
                "label": label.into(),
                "style": 1,
            }),
        }
    }

    /// Allows several lines of text.
    pub fn paragraph(mut self) -> Self {
        self.data["style"] = json!(2);
        self
    }

    pub fn required(mut self, value: bool) -> Self {
        self.data["required"] = json!(value);
        self
    }

    pub fn length(mut self, min: u16, max: u16) -> Self {
        self.data["min_length"] = json!(min);
        self.data["max_length"] = json!(max);
        self
    }

    pub fn placeholder(mut self, value: impl Into<String>) -> Self {
        self.data["placeholder"] = json!(value.into());
        self
    }

    pub fn build(self) -> Value {
        self.data
    }
}

/// Type of a slash command option.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum OptionType {
    String = 3,
    Integer = 4,
    Boolean = 5,
    User = 6,
    Channel = 7,
    Role = 8,
    Mentionable = 9,
    Number = 10,
    Attachment = 11,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SlashCommandBuilder {
    data: Value,
}

impl SlashCommandBuilder {
    pub fn new(name: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            data: json!({
                "name": name.into(),
                "description": description.into(),
                "type": 1,
            }),
        }
    }

    /// Adds an option. Required options must come first.
    pub fn option(
        mut self,
        kind: OptionType,
        name: impl Into<String>,
        description: impl Into<String>,
        required: bool,
    ) -> Self {
        let option = json!({
            "type": kind as u8,
            "name": name.into(),
            "description": description.into(),
            "required": required,
        });
        push(&mut self.data["options"], option);
        self
    }

    /// Shows the command only to members with these permissions.
    pub fn default_member_permissions(mut self, permissions: Permissions) -> Self {
        self.data["default_member_permissions"] = json!(permissions);
        self
    }

    pub fn dm_permission(mut self, value: bool) -> Self {
        self.data["dm_permission"] = json!(value);
        self
    }

    pub fn build(self) -> Value {
        self.data
    }
}
