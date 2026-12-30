//! Gateway client: identify, heartbeat, reconnect and event dispatch.
//!
//! This works the way the official `@jubbio/core` 2.0.1 JavaScript SDK does. A dropped
//! connection isn't resumed; the client identifies again and starts a new session, so
//! you miss the events sent in between.

use std::{ops::BitOr, time::Duration};

use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::{
    sync::mpsc,
    time::{sleep, sleep_until, timeout, Instant},
};
use tokio_tungstenite::{connect_async, tungstenite::Message as WsMessage};

use crate::{events::GatewayEvent, sharding::ShardConfig, Error, Result};

const DEFAULT_GATEWAY: &str = "wss://realtime.jubbio.com/ws/bot";
const MAX_RECONNECT_ATTEMPTS: u32 = 5;
const READY_TIMEOUT: Duration = Duration::from_secs(30);
const REIDENTIFY_DELAY: Duration = Duration::from_secs(5);

mod opcode {
    pub const DISPATCH: u64 = 0;
    pub const HEARTBEAT: u64 = 1;
    pub const IDENTIFY: u64 = 2;
    pub const VOICE_STATE_UPDATE: u64 = 4;
    pub const RECONNECT: u64 = 7;
    pub const INVALID_SESSION: u64 = 9;
    pub const HELLO: u64 = 10;
}

/// Event groups the bot subscribes to. Combine them with `|`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Intents(pub u32);

impl Intents {
    pub const GUILDS: Self = Self(1);
    /// Privileged: Jubbio must approve it for the bot.
    pub const GUILD_MEMBERS: Self = Self(1 << 1);
    pub const GUILD_MODERATION: Self = Self(1 << 2);
    pub const GUILD_EMOJIS_AND_STICKERS: Self = Self(1 << 3);
    pub const GUILD_INTEGRATIONS: Self = Self(1 << 4);
    pub const GUILD_WEBHOOKS: Self = Self(1 << 5);
    pub const GUILD_INVITES: Self = Self(1 << 6);
    pub const GUILD_VOICE_STATES: Self = Self(1 << 7);
    /// Privileged: Jubbio must approve it for the bot.
    pub const GUILD_PRESENCES: Self = Self(1 << 8);
    pub const GUILD_MESSAGES: Self = Self(1 << 9);
    pub const GUILD_MESSAGE_REACTIONS: Self = Self(1 << 10);
    pub const GUILD_MESSAGE_TYPING: Self = Self(1 << 11);
    pub const DIRECT_MESSAGES: Self = Self(1 << 12);
    pub const DIRECT_MESSAGE_REACTIONS: Self = Self(1 << 13);
    pub const DIRECT_MESSAGE_TYPING: Self = Self(1 << 14);
    /// Privileged: Jubbio must approve it for the bot.
    pub const MESSAGE_CONTENT: Self = Self(1 << 15);
    pub const GUILD_SCHEDULED_EVENTS: Self = Self(1 << 16);
    pub const AUTO_MODERATION_CONFIGURATION: Self = Self(1 << 20);
    pub const AUTO_MODERATION_EXECUTION: Self = Self(1 << 21);
}

impl BitOr for Intents {
    type Output = Self;
    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

/// Settings for a gateway connection. You normally get one from `Client::gateway`.
#[derive(Clone)]
pub struct GatewayBuilder {
    url: String,
    token: String,
    intents: Intents,
    shard: ShardConfig,
}

impl GatewayBuilder {
    pub fn new(token: impl Into<String>, intents: Intents) -> Self {
        Self {
            url: DEFAULT_GATEWAY.to_owned(),
            token: token.into(),
            intents,
            shard: ShardConfig {
                shard_id: 0,
                shard_count: 1,
            },
        }
    }

    pub fn url(mut self, value: impl Into<String>) -> Self {
        self.url = value.into();
        self
    }

    pub fn shard(mut self, value: ShardConfig) -> Self {
        self.shard = value;
        self
    }

    /// Starts connecting in a background task. Must be called inside a Tokio runtime.
    pub fn connect(self) -> Gateway {
        let (sender, events) = mpsc::unbounded_channel();
        let (commands, mut command_queue) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            tokio::select! {
                _ = sender.closed() => {}
                error = self.run(&sender, &mut command_queue) => {
                    if let Some(error) = error {
                        let _ = sender.send(Err(error));
                    }
                }
            }
        });
        Gateway {
            events,
            sender: GatewaySender { commands },
        }
    }

    /// Runs sessions until the gateway ends the connection for good.
    async fn run(&self, events: &EventSender, commands: &mut CommandQueue) -> Option<Error> {
        let mut attempts = 0;
        loop {
            match self.session(events, commands, &mut attempts).await {
                Ok(()) => return None,
                Err(Disconnect::Fatal(error)) => return Some(error),
                Err(Disconnect::Retry(error)) => {
                    if attempts == MAX_RECONNECT_ATTEMPTS {
                        return Some(error);
                    }
                    sleep(Duration::from_secs(1 << attempts)).await;
                    attempts += 1;
                }
            }
        }
    }

    /// Connects and stays connected until something goes wrong. `Ok` means the gateway
    /// closed the connection normally. `attempts` is reset once the session is READY.
    async fn session(
        &self,
        events: &EventSender,
        commands: &mut CommandQueue,
        attempts: &mut u32,
    ) -> std::result::Result<(), Disconnect> {
        let mut connection = timeout(READY_TIMEOUT, GatewayConnection::connect(&self.url))
            .await
            .map_err(|_| Disconnect::retry("timed out while connecting"))??;
        let mut session = Session::new();

        loop {
            let frame = tokio::select! {
                frame = connection.next_frame() => frame?,
                _ = wait_until(session.heartbeat_at) => {
                    let heartbeat = session.heartbeat()?;
                    connection.send_json(&heartbeat).await?;
                    continue;
                }
                _ = wait_until(session.identify_at) => {
                    session.identify_at = None;
                    connection.send_json(&self.identify()).await?;
                    continue;
                }
                _ = wait_until(session.ready_deadline) => {
                    return Err(Disconnect::retry("timed out waiting for READY"));
                }
                Some(command) = commands.recv(), if session.is_ready() => {
                    connection.send_json(&command).await?;
                    continue;
                }
            };

            let text = match frame {
                Frame::Text(text) => text,
                Frame::Closed(Some((1000, _))) => return Ok(()),
                Frame::Closed(Some((code, reason))) => {
                    return Err(Disconnect::from_code(code.into(), reason))
                }
                Frame::Closed(None) => {
                    return Err(Disconnect::retry("connection closed without a close code"))
                }
            };
            session.heard_back = true;

            // One frame can carry several newline-separated payloads.
            for line in text.lines().filter(|line| !line.trim().is_empty()) {
                let payload = serde_json::from_str(line).map_err(Error::from)?;
                if let Some(event) = session.receive(payload)? {
                    if event.name == "READY" {
                        *attempts = 0;
                    }
                    let _ = events.send(Ok(event));
                }
            }
        }
    }

    fn identify(&self) -> Value {
        json!({
            "op": opcode::IDENTIFY,
            "d": {
                "token": format!("Bot {}", self.token),
                "intents": self.intents.0,
                "shard": [self.shard.shard_id, self.shard.shard_count],
            }
        })
    }
}

type EventSender = mpsc::UnboundedSender<Result<GatewayEvent>>;
type CommandQueue = mpsc::UnboundedReceiver<Value>;

/// What we need to remember about the current connection.
struct Session {
    sequence: Option<u64>,
    heartbeat_interval: Duration,
    heartbeat_at: Option<Instant>,
    /// Whether anything arrived since the last heartbeat.
    heard_back: bool,
    identify_at: Option<Instant>,
    /// Set until READY arrives.
    ready_deadline: Option<Instant>,
}

impl Session {
    fn new() -> Self {
        Self {
            sequence: None,
            heartbeat_interval: Duration::ZERO,
            heartbeat_at: None,
            heard_back: true,
            identify_at: None,
            ready_deadline: Some(Instant::now() + READY_TIMEOUT),
        }
    }

    fn is_ready(&self) -> bool {
        self.ready_deadline.is_none()
    }

    /// Schedules the next heartbeat and returns the one to send now.
    fn heartbeat(&mut self) -> std::result::Result<Value, Disconnect> {
        // Every heartbeat is acknowledged, so silence means a dead connection.
        if !self.heard_back {
            return Err(Disconnect::retry(
                "gateway stopped responding to heartbeats",
            ));
        }
        self.heard_back = false;
        self.heartbeat_at = Some(Instant::now() + self.heartbeat_interval);
        Ok(json!({ "op": opcode::HEARTBEAT, "d": self.sequence }))
    }

    /// Handles one payload and returns the event in it, if there is one.
    fn receive(
        &mut self,
        payload: Payload,
    ) -> std::result::Result<Option<GatewayEvent>, Disconnect> {
        self.sequence = payload.s.or(self.sequence);

        match payload.op {
            opcode::HELLO => {
                let interval = payload.d["heartbeat_interval"].as_u64().unwrap_or(0);
                if interval == 0 {
                    return Err(Disconnect::retry("HELLO has no heartbeat interval"));
                }
                let now = Instant::now();
                self.heartbeat_interval = Duration::from_millis(interval);
                self.heartbeat_at = Some(now + self.heartbeat_interval);
                self.identify_at = Some(now);
            }
            opcode::DISPATCH => {
                let name = payload.t.unwrap_or_default();
                if name == "READY" {
                    self.ready_deadline = None;
                }
                return Ok(Some(GatewayEvent {
                    name,
                    data: payload.d,
                }));
            }
            opcode::INVALID_SESSION => {
                if let Some(code) = payload.d["code"].as_u64() {
                    let reason = payload.d["message"].as_str().unwrap_or_default();
                    let error = Disconnect::from_code(code, reason.to_owned());
                    if matches!(error, Disconnect::Fatal(_)) {
                        return Err(error);
                    }
                }
                let at = Instant::now() + REIDENTIFY_DELAY;
                self.identify_at = Some(at);
                self.ready_deadline = Some(at + READY_TIMEOUT);
            }
            opcode::RECONNECT => return Err(Disconnect::retry("gateway requested a reconnect")),
            _ => {}
        }
        Ok(None)
    }
}

/// Never finishes if there is nothing to wait for.
async fn wait_until(at: Option<Instant>) {
    match at {
        Some(at) => sleep_until(at).await,
        None => std::future::pending().await,
    }
}

/// A running gateway connection. Dropping it disconnects.
///
/// Heartbeats and reconnects run in the background, so a slow event handler won't
/// break the connection. Unread events pile up in memory, and there is no limit.
pub struct Gateway {
    events: mpsc::UnboundedReceiver<Result<GatewayEvent>>,
    sender: GatewaySender,
}

/// Whether the bot joins a voice channel muted or deafened.
#[derive(Debug, Clone, Copy, Default)]
pub struct VoiceOptions {
    pub self_mute: bool,
    pub self_deaf: bool,
}

/// Sends commands to the gateway. Cheap to clone and usable from other tasks.
///
/// Commands you send before the connection is ready wait until it is.
#[derive(Clone)]
pub struct GatewaySender {
    commands: mpsc::UnboundedSender<Value>,
}

impl GatewaySender {
    /// Joins or moves to a voice channel. Jubbio answers with a `VOICE_SERVER_UPDATE`
    /// event that holds the LiveKit credentials.
    pub fn join_voice(&self, guild: &str, channel: &str, options: VoiceOptions) -> Result<()> {
        self.voice_state(guild, Some(channel), options)
    }

    pub fn leave_voice(&self, guild: &str) -> Result<()> {
        self.voice_state(guild, None, VoiceOptions::default())
    }

    fn voice_state(&self, guild: &str, channel: Option<&str>, options: VoiceOptions) -> Result<()> {
        let command = json!({
            "op": opcode::VOICE_STATE_UPDATE,
            "d": {
                "guild_id": guild,
                "channel_id": channel,
                "self_mute": options.self_mute,
                "self_deaf": options.self_deaf,
            }
        });
        self.commands
            .send(command)
            .map_err(|_| Error::WebSocket("gateway connection has ended".into()))
    }
}

impl Gateway {
    pub fn sender(&self) -> GatewaySender {
        self.sender.clone()
    }

    /// Next event, including `READY`. Returns an error when the connection cannot be
    /// (re)established, for example for a rejected token, and `None` after it has ended.
    pub async fn next_event(&mut self) -> Option<Result<GatewayEvent>> {
        self.events.recv().await
    }
}

#[derive(Deserialize)]
struct Payload {
    op: u64,
    #[serde(default)]
    d: Value,
    s: Option<u64>,
    t: Option<String>,
}

/// Why a connection ended, and whether trying again makes sense.
enum Disconnect {
    Retry(Error),
    Fatal(Error),
}

impl From<Error> for Disconnect {
    fn from(error: Error) -> Self {
        Self::Retry(error)
    }
}

impl Disconnect {
    fn retry(message: &str) -> Self {
        Self::Retry(Error::WebSocket(message.to_owned()))
    }

    fn from_code(code: u64, reason: String) -> Self {
        let error = Error::GatewayClosed { code, reason };
        match code {
            // Authentication failed, invalid shard, sharding required, disallowed intents.
            4004 | 4010 | 4011 | 4014 => Self::Fatal(error),
            _ => Self::Retry(error),
        }
    }
}

enum Frame {
    Text(String),
    Closed(Option<(u16, String)>),
}

/// Low-level WebSocket transport, without identify, heartbeats or reconnects.
/// Use [`GatewayBuilder`] unless you want to handle the protocol yourself.
pub struct GatewayConnection {
    socket: tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
}

impl GatewayConnection {
    pub async fn connect(url: &str) -> Result<Self> {
        let (socket, _) = connect_async(url).await.map_err(ws_error)?;
        Ok(Self { socket })
    }

    pub async fn send_text(&mut self, payload: &str) -> Result<()> {
        self.socket
            .send(WsMessage::Text(payload.to_owned().into()))
            .await
            .map_err(ws_error)
    }

    pub async fn send_json(&mut self, payload: &Value) -> Result<()> {
        self.send_text(&payload.to_string()).await
    }

    pub async fn next_text(&mut self) -> Result<Option<String>> {
        Ok(match self.next_frame().await? {
            Frame::Text(text) => Some(text),
            Frame::Closed(_) => None,
        })
    }

    /// Cancel-safe. Tungstenite answers pings itself.
    async fn next_frame(&mut self) -> Result<Frame> {
        while let Some(frame) = self.socket.next().await {
            match frame.map_err(ws_error)? {
                WsMessage::Text(text) => return Ok(Frame::Text(text.to_string())),
                WsMessage::Close(close) => {
                    return Ok(Frame::Closed(
                        close.map(|c| (c.code.into(), c.reason.to_string())),
                    ))
                }
                _ => {}
            }
        }
        Ok(Frame::Closed(None))
    }
}

fn ws_error(error: tokio_tungstenite::tungstenite::Error) -> Error {
    Error::WebSocket(error.to_string())
}
