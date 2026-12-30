use jubbio_rs::{events::GatewayEvent, Event};
use serde_json::{json, Value};

fn parse(name: &str, data: Value) -> Event {
    let name = name.to_owned();
    GatewayEvent { name, data }.parse().unwrap()
}

#[test]
fn ready_accepts_numeric_ids() {
    let data = json!({
        "user": {"id": 1, "username": "bot"}, "application": {"id": 2}, "guilds": [{"id": "3"}]
    });
    let Event::Ready(ready) = parse("READY", data) else {
        panic!("wrong event");
    };
    assert_eq!(ready.user.id.as_deref(), Some("1"));
    assert_eq!(ready.application.id, "2");
    assert_eq!(ready.guilds[0].id.as_deref(), Some("3"));
}

#[test]
fn message_author_gets_the_separate_user_id() {
    let data = json!({"id": "9", "user_id": 7, "author": {"username": "ada"}, "content": "hi"});
    let Event::MessageCreate(message) = parse("MESSAGE_CREATE", data) else {
        panic!("wrong event");
    };
    assert_eq!(message.author.unwrap().id.as_deref(), Some("7"));
}

#[test]
fn channel_type_is_read() {
    let Event::ChannelCreate(channel) = parse("CHANNEL_CREATE", json!({"id": "1", "type": 2}))
    else {
        panic!("wrong event");
    };
    assert_eq!(channel.channel_type, Some(2));
}

#[test]
fn leaving_voice_has_no_channel() {
    let data = json!({"guild_id": "1", "user_id": 2, "channel_id": null});
    let Event::VoiceStateUpdate(state) = parse("VOICE_STATE_UPDATE", data) else {
        panic!("wrong event");
    };
    assert_eq!(state.channel_id, None);
}

#[test]
fn unknown_events_are_kept_and_malformed_ones_are_errors() {
    assert!(matches!(parse("NEW_THING", json!(1)), Event::Other(event) if event.data == 1));
    // Non-object message data must not panic.
    let malformed = GatewayEvent {
        name: "MESSAGE_CREATE".into(),
        data: json!([1]),
    };
    assert!(malformed.parse().is_err());
}
