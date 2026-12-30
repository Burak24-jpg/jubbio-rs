use jubbio_rs::{
    builders::{
        ButtonBuilder, EmbedBuilder, ModalBuilder, OptionType, SlashCommandBuilder,
        TextInputBuilder,
    },
    permissions::Permissions,
    Client, Error,
};
use serde_json::json;

#[test]
fn embed_builder_creates_fields() {
    let value = EmbedBuilder::new()
        .title("Title")
        .description("Body")
        .field("Name", "Value", true)
        .build();
    assert_eq!(value["title"], "Title");
    assert_eq!(value["fields"][0]["name"], "Name");
}

#[test]
fn button_builder_sets_custom_id() {
    let value = ButtonBuilder::new("confirm", "Confirm")
        .disabled(true)
        .build();
    assert_eq!(value["custom_id"], "confirm");
    assert_eq!(value["disabled"], true);
}

#[test]
fn slash_command_builder_sets_name() {
    let value = SlashCommandBuilder::new("ping", "Pong").build();
    assert_eq!(value["name"], "ping");
}

#[test]
fn client_rejects_tokens_that_cannot_be_sent() {
    for token in ["", " \r\n", "\u{16}", "sec\nret", "sec\u{200b}ret"] {
        let error = Client::builder(token).build().err().unwrap();
        assert!(matches!(error, Error::Configuration(_)), "{token:?}");
        assert!(!error.to_string().contains("sec"));
    }
    assert!(Client::builder(" secret\r\n").build().is_ok());
}

#[test]
fn modal_inputs_get_their_own_rows() {
    let input = TextInputBuilder::new("why", "Why?")
        .paragraph()
        .length(1, 500);
    let value = ModalBuilder::new("form", "Form").input(input).build();
    assert_eq!(
        value["components"],
        json!([{"type": 1, "components": [{
            "type": 4, "custom_id": "why", "label": "Why?", "style": 2,
            "min_length": 1, "max_length": 500
        }]}])
    );
}

#[test]
fn command_options_and_permissions_are_written() {
    let value = SlashCommandBuilder::new("warn", "Warns a member")
        .option(OptionType::User, "user", "Who", true)
        .default_member_permissions(Permissions::KICK_MEMBERS)
        .build();
    assert_eq!(value["default_member_permissions"], "2");
    assert_eq!(
        value["options"],
        json!([{"type": 6, "name": "user", "description": "Who", "required": true}])
    );
}
