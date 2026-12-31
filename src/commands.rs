//! Runs a function of yours for each slash command, button, select menu and modal.
//!
#![cfg_attr(feature = "gateway", doc = "```no_run")]
#![cfg_attr(not(feature = "gateway"), doc = "```ignore")]
//! use jubbio_rs::{
//!     builders::SlashCommandBuilder,
//!     commands::{Commands, Context, HandlerResult},
//!     Client,
//! };
//!
//! async fn ping(ctx: Context) -> HandlerResult {
//!     ctx.reply("Pong!").await?;
//!     Ok(())
//! }
//!
//! # async fn start() -> jubbio_rs::Result<()> {
//! let client = Client::builder("TOKEN").build()?;
//! Commands::new()
//!     .command(SlashCommandBuilder::new("ping", "Replies with Pong!"), ping)
//!     .run(client, Some("GUILD_ID"))
//!     .await
//! # }
//! ```

use std::{
    collections::HashMap,
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex, PoisonError},
};

use serde_json::Value;

use crate::{
    builders::{ModalBuilder, SlashCommandBuilder},
    CreateMessage, Interaction, InteractionResponseType, RestClient, Result, EPHEMERAL,
};

pub type HandlerError = Box<dyn std::error::Error + Send + Sync>;
/// What a handler returns. `?` works on most error types.
pub type HandlerResult = std::result::Result<(), HandlerError>;

type HandlerFuture = Pin<Box<dyn Future<Output = HandlerResult> + Send>>;
type Handler<S> = Box<dyn Fn(Context<S>) -> HandlerFuture + Send + Sync>;
type ErrorHandler = Box<dyn Fn(&str, HandlerError) + Send + Sync>;

/// One use of a command, button, menu or modal, and the ways to answer it.
pub struct Context<S = ()> {
    pub rest: RestClient,
    pub interaction: Interaction,
    /// What you passed to [`Commands::with_state`].
    pub state: Arc<S>,
    argument: Option<String>,
    answer: Mutex<Answer>,
}

/// How far we are with answering an interaction.
#[derive(Clone, Copy)]
enum Answer {
    None,
    Deferred { private: bool },
    Sent,
}

impl<S> Context<S> {
    pub fn new(rest: RestClient, interaction: Interaction, state: Arc<S>) -> Self {
        Self {
            rest,
            interaction,
            state,
            argument: None,
            answer: Mutex::new(Answer::None),
        }
    }

    /// The rest of the `custom_id`: `42` if a handler for `close` got `close:42`.
    ///
    /// Users can send any `custom_id` they like, so check what they may do.
    pub fn argument(&self) -> Option<&str> {
        self.argument.as_deref()
    }

    /// Text of a string option of the command.
    pub fn text(&self, option: &str) -> Option<&str> {
        self.interaction.option(option)?.as_str()
    }

    /// Value of an integer option of the command.
    pub fn integer(&self, option: &str) -> Option<i64> {
        self.interaction.option(option)?.as_i64()
    }

    /// Answers with a message everyone can see. Fills in the answer after `defer`, and
    /// sends another message if you've already replied.
    pub async fn reply(&self, message: impl Into<CreateMessage>) -> Result<()> {
        self.send(message.into()).await
    }

    /// Like `reply`, but only the user sees it. After `defer` the answer stays public,
    /// so use `defer_private` there.
    pub async fn reply_private(&self, message: impl Into<CreateMessage>) -> Result<()> {
        let mut message = message.into();
        message.flags = Some(message.flags.unwrap_or(0) | EPHEMERAL);
        self.send(message).await
    }

    async fn send(&self, mut message: CreateMessage) -> Result<()> {
        let answer = self.answer();
        if let Answer::Deferred { private: false } = answer {
            message.flags = message.flags.map(|flags| flags & !EPHEMERAL);
        }
        let payload = serde_json::to_value(message)?;
        match answer {
            Answer::None => {
                let kind = InteractionResponseType::ChannelMessage;
                self.respond(kind, &payload).await?;
            }
            Answer::Deferred { private } => {
                self.rest
                    .edit_interaction_response(&self.interaction, &payload, private)
                    .await?;
            }
            Answer::Sent => {
                self.rest
                    .create_followup(&self.interaction, &payload)
                    .await?
            }
        }
        self.set_answer(Answer::Sent);
        Ok(())
    }

    /// Buys time for slow work. Call `reply` when you're done.
    pub async fn defer(&self) -> Result<()> {
        self.start_deferred(false).await
    }

    /// Like `defer`, but only the user will see the answer.
    pub async fn defer_private(&self) -> Result<()> {
        self.start_deferred(true).await
    }

    async fn start_deferred(&self, private: bool) -> Result<()> {
        self.rest
            .defer_interaction(&self.interaction, private)
            .await?;
        self.set_answer(Answer::Deferred { private });
        Ok(())
    }

    /// Changes the message that the clicked button or menu is on.
    pub async fn update(&self, message: impl Into<CreateMessage>) -> Result<()> {
        let payload = serde_json::to_value(message.into())?;
        self.respond(InteractionResponseType::UpdateMessage, &payload)
            .await
    }

    /// Opens a modal. This has to be the first answer.
    pub async fn show_modal(&self, modal: ModalBuilder) -> Result<()> {
        self.respond(InteractionResponseType::Modal, &modal.build())
            .await
    }

    async fn respond(&self, kind: InteractionResponseType, data: &Value) -> Result<()> {
        self.rest
            .create_interaction_response(&self.interaction, kind, Some(data))
            .await?;
        self.set_answer(Answer::Sent);
        Ok(())
    }

    fn answer(&self) -> Answer {
        *self.answer.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set_answer(&self, answer: Answer) {
        *self.answer.lock().unwrap_or_else(PoisonError::into_inner) = answer;
    }
}

/// Your bot's commands and components, each with its handler.
///
/// Component and modal handlers also get IDs that continue with a colon: a handler for
/// `close` is called for `close:42` too, and finds the `42` in [`Context::argument`].
pub struct Commands<S = ()> {
    state: Arc<S>,
    definitions: Vec<Value>,
    commands: HashMap<String, Handler<S>>,
    components: HashMap<String, Handler<S>>,
    modals: HashMap<String, Handler<S>>,
    on_error: ErrorHandler,
}

impl Commands {
    pub fn new() -> Self {
        Self::with_state(())
    }
}

impl Default for Commands {
    fn default() -> Self {
        Self::new()
    }
}

impl<S: Send + Sync + 'static> Commands<S> {
    /// Shares `state` with every handler, as [`Context::state`].
    pub fn with_state(state: S) -> Self {
        Self {
            state: Arc::new(state),
            definitions: Vec::new(),
            commands: HashMap::new(),
            components: HashMap::new(),
            modals: HashMap::new(),
            on_error: Box::new(|name, error| eprintln!("{name} failed: {error}")),
        }
    }

    pub fn command<F, Fut>(mut self, command: SlashCommandBuilder, handler: F) -> Self
    where
        F: Fn(Context<S>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = HandlerResult> + Send + 'static,
    {
        let definition = command.build();
        let name = definition["name"].as_str().unwrap_or_default().to_owned();
        self.definitions.push(definition);
        self.commands.insert(name, boxed(handler));
        self
    }

    /// Handles a button or select menu.
    pub fn component<F, Fut>(mut self, custom_id: impl Into<String>, handler: F) -> Self
    where
        F: Fn(Context<S>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = HandlerResult> + Send + 'static,
    {
        self.components.insert(custom_id.into(), boxed(handler));
        self
    }

    /// Handles a submitted modal.
    pub fn modal<F, Fut>(mut self, custom_id: impl Into<String>, handler: F) -> Self
    where
        F: Fn(Context<S>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = HandlerResult> + Send + 'static,
    {
        self.modals.insert(custom_id.into(), boxed(handler));
        self
    }

    /// Called with the command name or `custom_id` when a handler fails. By default the
    /// error is printed to stderr.
    pub fn on_error(
        mut self,
        handler: impl Fn(&str, HandlerError) + Send + Sync + 'static,
    ) -> Self {
        self.on_error = Box::new(handler);
        self
    }

    /// Adds the slash commands to a server, or globally without one. Other commands stay.
    pub async fn register(&self, rest: &RestClient, guild: Option<&str>) -> Result<()> {
        for definition in &self.definitions {
            match guild {
                Some(guild) => rest.create_guild_command(guild, definition).await?,
                None => rest.create_global_command(definition).await?,
            };
        }
        Ok(())
    }

    /// Runs the handler for an interaction and returns whether there was one. Use this
    /// with [`Commands::register`] if you have your own event loop.
    pub async fn dispatch(&self, rest: &RestClient, interaction: Interaction) -> bool {
        // 2 is a command, 3 a component, 5 a modal.
        let (handlers, name) = match interaction.kind {
            2 => (&self.commands, interaction.command_name()),
            3 => (&self.components, interaction.custom_id()),
            5 => (&self.modals, interaction.custom_id()),
            _ => return false,
        };
        let name = name.unwrap_or_default().to_owned();
        let found = if interaction.kind == 2 {
            handlers.get(&name).map(|handler| (handler, None))
        } else {
            find_by_id(handlers, &name)
        };
        let Some((handler, argument)) = found else {
            return false;
        };

        let mut context = Context::new(rest.clone(), interaction, self.state.clone());
        context.argument = argument.map(str::to_owned);
        if let Err(error) = handler(context).await {
            (self.on_error)(&name, error);
        }
        true
    }

    /// Connects, registers the commands and handles interactions until the connection
    /// ends for good. Handlers run side by side, so a slow one doesn't block the rest.
    ///
    /// Without a `guild` the commands are registered globally.
    #[cfg(feature = "gateway")]
    pub async fn run(self, client: crate::Client, guild: Option<&str>) -> Result<()> {
        let gateway = client.gateway(crate::Intents::GUILDS).connect();
        self.serve(gateway, client.rest, guild).await
    }

    #[cfg(feature = "gateway")]
    async fn serve(
        self,
        mut gateway: crate::Gateway,
        mut rest: RestClient,
        guild: Option<&str>,
    ) -> Result<()> {
        let commands = Arc::new(self);
        let mut registered = false;

        while let Some(event) = gateway.next_event().await {
            let event = event?;
            match event.name.as_str() {
                // READY comes again after every reconnect.
                "READY" if !registered => {
                    let ready: crate::Ready = serde_json::from_value(event.data)?;
                    rest.set_application_id(ready.application.id);
                    commands.register(&rest, guild).await?;
                    registered = true;
                }
                "INTERACTION_CREATE" => match serde_json::from_value(event.data) {
                    Ok(interaction) => {
                        let (commands, rest) = (commands.clone(), rest.clone());
                        tokio::spawn(async move { commands.dispatch(&rest, interaction).await });
                    }
                    Err(error) => (commands.on_error)("INTERACTION_CREATE", error.into()),
                },
                _ => {}
            }
        }
        Ok(())
    }
}

fn boxed<S, F, Fut>(handler: F) -> Handler<S>
where
    F: Fn(Context<S>) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = HandlerResult> + Send + 'static,
{
    Box::new(move |context| Box::pin(handler(context)))
}

/// Looks up `a:b:c`, then `a:b`, then `a`, and returns what's left after the colon.
fn find_by_id<'a, S>(
    handlers: &'a HashMap<String, Handler<S>>,
    id: &'a str,
) -> Option<(&'a Handler<S>, Option<&'a str>)> {
    let mut prefix = id;
    loop {
        if let Some(handler) = handlers.get(prefix) {
            return Some((handler, id.get(prefix.len() + 1..)));
        }
        prefix = &prefix[..prefix.rfind(':')?];
    }
}

#[cfg(all(test, feature = "gateway"))]
mod tests {
    use futures_util::{SinkExt, StreamExt};
    use serde_json::json;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
        sync::mpsc,
    };
    use tokio_tungstenite::{accept_async, tungstenite::Message};

    use super::*;
    use crate::{Client, Intents};

    /// Connects twice; only the second session gets a command to answer.
    async fn mock_gateway(listener: TcpListener) {
        for session in 1..=2 {
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = accept_async(stream).await.unwrap();
            let hello = json!({ "op": 10, "d": { "heartbeat_interval": 60_000 } });
            socket.send(hello.to_string().into()).await.unwrap();
            assert!(matches!(socket.next().await, Some(Ok(Message::Text(_)))));
            let ready = json!({ "op": 0, "t": "READY", "s": 1, "d": {
                "user": { "id": "1" }, "application": { "id": "20" }
            }});
            socket.send(ready.to_string().into()).await.unwrap();
            if session == 1 {
                let reconnect = json!({ "op": 7 }).to_string();
                socket.send(reconnect.into()).await.unwrap();
                continue;
            }
            let interaction = json!({ "op": 0, "t": "INTERACTION_CREATE", "s": 2, "d": {
                "id": "10", "application_id": "20", "type": 2, "token": "secret",
                "data": { "name": "ping" }
            }});
            socket.send(interaction.to_string().into()).await.unwrap();
            socket.close(None).await.unwrap();
            while let Some(Ok(_)) = socket.next().await {}
        }
    }

    /// Answers every request with `{}` and reports its request line.
    async fn mock_api(listener: TcpListener, lines: mpsc::UnboundedSender<String>) {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = vec![0; 4096];
            let length = stream.read(&mut request).await.unwrap();
            let request = String::from_utf8_lossy(&request[..length]).into_owned();
            let line = request.lines().next().unwrap().to_owned();
            stream
                .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}")
                .await
                .unwrap();
            let _ = lines.send(line);
        }
    }

    #[tokio::test]
    async fn registers_once_and_answers_after_a_reconnect() {
        let gateway = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let api = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let gateway_url = format!("ws://{}", gateway.local_addr().unwrap());
        let api_url = format!("http://{}", api.local_addr().unwrap());
        let (sender, mut lines) = mpsc::unbounded_channel();
        tokio::spawn(mock_gateway(gateway));
        tokio::spawn(mock_api(api, sender));

        let client = Client::builder("t").api_url(api_url).build().unwrap();
        let gateway = client.gateway(Intents::GUILDS).url(gateway_url).connect();
        let ping = SlashCommandBuilder::new("ping", "Pong");
        let commands = Commands::new().command(ping, |ctx: Context| async move {
            ctx.reply("Pong!").await?;
            Ok(())
        });
        tokio::spawn(commands.serve(gateway, client.rest, Some("30")));

        let mut seen = Vec::new();
        for _ in 0..2 {
            let line = tokio::time::timeout(std::time::Duration::from_secs(10), lines.recv());
            seen.push(line.await.unwrap().unwrap());
        }
        assert_eq!(
            seen,
            [
                "POST /applications/20/guilds/30/commands HTTP/1.1",
                "POST /interactions/10/secret/callback HTTP/1.1"
            ]
        );
    }
}
