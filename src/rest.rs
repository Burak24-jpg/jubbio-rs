use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use reqwest::{
    header,
    multipart::{Form, Part},
    Method, RequestBuilder, Response, StatusCode,
};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use tokio::time::{sleep_until, Instant};
use url::Url;

use crate::{
    Error, FileUpload, Interaction, InteractionResponseType, Message, Result, User, EPHEMERAL,
};

const MAX_RATE_LIMIT_RETRIES: u32 = 3;

/// Client for the Jubbio REST API.
///
/// If Jubbio answers with HTTP 429, the client waits as long as it's told to and tries
/// again, up to three times. After that you get an [`Error::Api`]. The timeout counts
/// for each attempt, not for the wait. Clones share their rate limits.
#[derive(Clone)]
pub struct RestClient {
    http: reqwest::Client,
    base_url: String,
    auth_scheme: String,
    token: String,
    application_id: Option<String>,
    rate_limits: Arc<Mutex<RateLimits>>,
}

/// When requests may be sent again, for all routes and per route.
#[derive(Default)]
struct RateLimits {
    global: Option<Instant>,
    routes: HashMap<String, Instant>,
}

impl RateLimits {
    fn blocked_until(&self, route: &str) -> Option<Instant> {
        self.global
            .max(self.routes.get(route).copied())
            .filter(|at| *at > Instant::now())
    }

    fn block(&mut self, route: &str, global: bool, wait: Duration) {
        let now = Instant::now();
        let until = now + wait;
        if global {
            self.global = self.global.max(Some(until));
        } else {
            self.routes.retain(|_, at| *at > now);
            let at = self.routes.entry(route.to_owned()).or_insert(until);
            *at = until.max(*at);
        }
    }
}

#[derive(serde::Deserialize)]
struct MessagesResponse {
    #[serde(default)]
    messages: Vec<Message>,
}

impl RestClient {
    pub(crate) fn new(
        http: reqwest::Client,
        base_url: String,
        auth_scheme: String,
        token: String,
        application_id: Option<String>,
    ) -> Result<Self> {
        let parsed = Url::parse(&base_url)
            .map_err(|e| Error::Configuration(format!("invalid API URL: {e}")))?;

        if !matches!(parsed.scheme(), "https" | "http")
            || parsed.host_str().is_none()
            || !parsed.username().is_empty()
            || parsed.password().is_some()
        {
            return Err(Error::Configuration(
                "API URL must be a valid HTTP(S) URL without embedded credentials".into(),
            ));
        }

        if auth_scheme.trim().is_empty() {
            return Err(Error::Configuration(
                "authorization scheme cannot be empty".into(),
            ));
        }

        Ok(Self {
            http,
            base_url: base_url.trim_end_matches('/').to_owned(),
            auth_scheme,
            token,
            application_id,
            rate_limits: Arc::default(),
        })
    }

    #[cfg(feature = "gateway")]
    pub(crate) fn token(&self) -> &str {
        &self.token
    }

    fn endpoint(&self, path: &str) -> Result<Url> {
        // Never allow raw_json callers to redirect an authenticated request
        // to another host or replace the configured API prefix.
        if path.starts_with("//") || Url::parse(path).is_ok() {
            return Err(Error::Configuration(
                "API paths must be relative to the configured base URL".into(),
            ));
        }

        let base = format!("{}/", self.base_url);
        let base =
            Url::parse(&base).map_err(|e| Error::Configuration(format!("invalid API URL: {e}")))?;
        base.join(path.trim_start_matches('/'))
            .map_err(|e| Error::Configuration(format!("invalid API path: {e}")))
    }

    /// Sets the application ID that slash-command endpoints need, for example from the
    /// `READY` event.
    pub fn set_application_id(&mut self, id: impl Into<String>) {
        self.application_id = Some(id.into());
    }

    fn application_id(&self) -> Result<&str> {
        self.application_id.as_deref().filter(|id| !id.trim().is_empty()).ok_or_else(|| {
            Error::Configuration(
                "application ID is required for slash-command endpoints; set it with ClientBuilder::application_id() or RestClient::set_application_id()".into(),
            )
        })
    }

    /// Sends a request, waiting out rate limits. `add_body` runs for every attempt.
    async fn send(
        &self,
        method: Method,
        path: &str,
        add_body: impl Fn(RequestBuilder) -> Result<RequestBuilder>,
    ) -> Result<Response> {
        let url = self.endpoint(path)?;
        let auth = format!("{} {}", self.auth_scheme, self.token);
        let route = rate_limit_route(&method, path);

        for attempt in 0.. {
            while let Some(until) = self.blocked_until(&route) {
                sleep_until(until).await;
            }

            let req = self
                .http
                .request(method.clone(), url.clone())
                .header(header::AUTHORIZATION, &auth)
                .header(header::ACCEPT, "application/json");

            let response = add_body(req)?.send().await?;
            if response.status() != StatusCode::TOO_MANY_REQUESTS {
                return Ok(response);
            }

            let headers = response.headers().clone();
            let text = response.text().await.unwrap_or_default();
            let (global, wait) = parse_rate_limit(&headers, &text);
            self.rate_limits().block(&route, global, wait);

            if attempt == MAX_RATE_LIMIT_RETRIES {
                return Err(Error::Api {
                    status: StatusCode::TOO_MANY_REQUESTS.as_u16(),
                    body: text,
                });
            }
        }
        unreachable!("the last attempt returns")
    }

    /// Releases the lock before returning, so callers can wait without holding it.
    fn blocked_until(&self, route: &str) -> Option<Instant> {
        self.rate_limits().blocked_until(route)
    }

    fn rate_limits(&self) -> std::sync::MutexGuard<'_, RateLimits> {
        self.rate_limits
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) async fn request<T: DeserializeOwned, B: Serialize>(
        &self,
        method: Method,
        path: &str,
        body: Option<&B>,
    ) -> Result<T> {
        Self::decode(self.send(method, path, json_body(body)).await?).await
    }

    pub(crate) async fn request_empty<B: Serialize>(
        &self,
        method: Method,
        path: &str,
        body: Option<&B>,
    ) -> Result<()> {
        self.send_empty(method, path, json_body(body)).await
    }

    /// Like `send`, for calls whose response body is not needed.
    async fn send_empty(
        &self,
        method: Method,
        path: &str,
        add_body: impl Fn(RequestBuilder) -> Result<RequestBuilder>,
    ) -> Result<()> {
        // Interaction URLs contain a secret token, so keep the URL out of errors.
        let response = self
            .send(method, path, add_body)
            .await
            .map_err(|error| match error {
                Error::Http(error) => Error::Http(error.without_url()),
                other => other,
            })?;
        let status = response.status();

        if !status.is_success() {
            return Err(Error::Api {
                status: status.as_u16(),
                body: response.text().await.unwrap_or_default(),
            });
        }

        Ok(())
    }

    async fn decode<T: DeserializeOwned>(response: Response) -> Result<T> {
        let status = response.status();

        if !status.is_success() {
            return Err(Error::Api {
                status: status.as_u16(),
                body: response.text().await.unwrap_or_default(),
            });
        }

        // Some successful API operations return 204 No Content.
        if status == reqwest::StatusCode::NO_CONTENT {
            let empty = serde_json::json!(null);
            return serde_json::from_value(empty).map_err(Error::from);
        }

        Ok(response.json::<T>().await?)
    }

    /// Sends a JSON request to an endpoint that has no method here yet.
    ///
    /// `path` is relative to the API base URL. Leave out the base URL and any
    /// credentials.
    pub async fn raw_json<T: DeserializeOwned, B: Serialize>(
        &self,
        method: Method,
        path: &str,
        body: Option<&B>,
    ) -> Result<T> {
        self.request(method, path, body).await
    }

    /// Sends a message to a guild channel.
    pub async fn create_message(
        &self,
        guild: &str,
        channel: &str,
        payload: &Value,
    ) -> Result<Message> {
        self.request(
            Method::POST,
            &format!(
                "/bot/guilds/{}/channels/{}/messages",
                seg(guild),
                seg(channel)
            ),
            Some(payload),
        )
        .await
    }

    pub async fn edit_message(
        &self,
        guild: &str,
        channel: &str,
        message: &str,
        payload: &Value,
    ) -> Result<Message> {
        self.request(
            Method::PATCH,
            &format!(
                "/bot/guilds/{}/channels/{}/messages/{}",
                seg(guild),
                seg(channel),
                seg(message)
            ),
            Some(payload),
        )
        .await
    }

    pub async fn delete_message(&self, guild: &str, channel: &str, message: &str) -> Result<()> {
        self.request_empty::<Value>(
            Method::DELETE,
            &format!(
                "/bot/guilds/{}/channels/{}/messages/{}",
                seg(guild),
                seg(channel),
                seg(message)
            ),
            None,
        )
        .await
    }

    /// Gets channel messages. `query` may be `limit=50&before=123` or
    /// `?limit=50&before=123`; parameters are re-encoded safely.
    pub async fn get_messages(
        &self,
        guild: &str,
        channel: &str,
        query: Option<&str>,
    ) -> Result<Vec<Message>> {
        let mut path = format!(
            "/bot/guilds/{}/channels/{}/messages",
            seg(guild),
            seg(channel)
        );

        if let Some(query) = query {
            let raw = query.trim_start_matches('?');
            let pairs: Vec<(String, String)> = url::form_urlencoded::parse(raw.as_bytes())
                .map(|(key, value)| (key.into_owned(), value.into_owned()))
                .collect();

            if !pairs.is_empty() {
                let encoded = url::form_urlencoded::Serializer::new(String::new())
                    .extend_pairs(pairs)
                    .finish();
                path.push('?');
                path.push_str(&encoded);
            }
        }

        let response: MessagesResponse = self.request(Method::GET, &path, None::<&Value>).await?;
        Ok(response.messages)
    }

    pub async fn bulk_delete_messages(
        &self,
        guild: &str,
        channel: &str,
        ids: &[String],
    ) -> Result<()> {
        let body = serde_json::json!({ "messages": ids });
        self.request_empty(
            Method::POST,
            &format!(
                "/bot/guilds/{}/channels/{}/messages/bulk-delete",
                seg(guild),
                seg(channel)
            ),
            Some(&body),
        )
        .await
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
        let path = reaction_path(guild, channel, message, emoji);
        self.request_empty::<Value>(Method::PUT, &path, None).await
    }

    /// Removes the bot's own reaction. `emoji` is written as in `add_reaction`.
    pub async fn remove_reaction(
        &self,
        guild: &str,
        channel: &str,
        message: &str,
        emoji: &str,
    ) -> Result<()> {
        let path = reaction_path(guild, channel, message, emoji);
        self.request_empty::<Value>(Method::DELETE, &path, None)
            .await
    }

    pub async fn pin_message(&self, guild: &str, channel: &str, message: &str) -> Result<()> {
        self.request_empty::<Value>(
            Method::PUT,
            &format!(
                "/bot/guilds/{}/channels/{}/pins/{}",
                seg(guild),
                seg(channel),
                seg(message)
            ),
            None,
        )
        .await
    }

    pub async fn unpin_message(&self, guild: &str, channel: &str, message: &str) -> Result<()> {
        self.request_empty::<Value>(
            Method::DELETE,
            &format!(
                "/bot/guilds/{}/channels/{}/pins/{}",
                seg(guild),
                seg(channel),
                seg(message)
            ),
            None,
        )
        .await
    }

    pub async fn get_user(&self, user: &str) -> Result<User> {
        self.request(
            Method::GET,
            &format!("/bot/users/{}", seg(user)),
            None::<&Value>,
        )
        .await
    }

    pub async fn current_user(&self) -> Result<User> {
        self.request(Method::GET, "/bot/users/@me", None::<&Value>)
            .await
    }

    pub async fn get_invite(&self, code: &str) -> Result<Value> {
        self.request(
            Method::GET,
            &format!("/bot/invites/{}", seg(code)),
            None::<&Value>,
        )
        .await
    }

    pub async fn delete_invite(&self, code: &str) -> Result<()> {
        self.request_empty::<Value>(Method::DELETE, &format!("/bot/invites/{}", seg(code)), None)
            .await
    }

    /// Sends a DM to a user.
    pub async fn create_dm_message(&self, user: &str, payload: &Value) -> Result<Message> {
        let mut body = payload.clone();
        let object = body.as_object_mut().ok_or_else(|| {
            Error::Configuration("DM message payload must be a JSON object".into())
        })?;
        object.insert(
            "recipient_user_id".to_owned(),
            Value::String(user.to_owned()),
        );

        self.request(Method::POST, "/bot/dm", Some(&body)).await
    }

    /// Sends a DM to an existing DM channel.
    pub async fn create_dm_message_to_channel(
        &self,
        channel: &str,
        payload: &Value,
    ) -> Result<Message> {
        self.request(
            Method::POST,
            &format!("/bot/dm/{}", seg(channel)),
            Some(payload),
        )
        .await
    }

    /// Always fails, and is only here for compatibility. Jubbio's bot SDK has no way to
    /// create a DM channel by itself; it sends DMs straight to `/bot/dm`.
    pub async fn create_dm(&self, _user: &str) -> Result<Value> {
        Err(Error::Unsupported(
            "creating a DM channel separately; use create_dm_message instead",
        ))
    }

    pub async fn get_channel_webhooks(&self, guild: &str, channel: &str) -> Result<Value> {
        self.request(
            Method::GET,
            &format!(
                "/bot/guilds/{}/channels/{}/webhooks",
                seg(guild),
                seg(channel)
            ),
            None::<&Value>,
        )
        .await
    }

    pub async fn create_webhook(
        &self,
        guild: &str,
        channel: &str,
        payload: &Value,
    ) -> Result<Value> {
        self.request(
            Method::POST,
            &format!(
                "/bot/guilds/{}/channels/{}/webhooks",
                seg(guild),
                seg(channel)
            ),
            Some(payload),
        )
        .await
    }

    /// Sends a message with files to a guild channel.
    pub async fn create_message_with_files(
        &self,
        guild: &str,
        channel: &str,
        payload: &Value,
        files: &[FileUpload],
    ) -> Result<Message> {
        let path = format!(
            "/bot/guilds/{}/channels/{}/messages",
            seg(guild),
            seg(channel)
        );
        let body = |req| form_body(req, payload, files, |_| "files".into());
        Self::decode(self.send(Method::POST, &path, body).await?).await
    }

    /// Sends a DM with files directly to a user.
    pub async fn create_dm_message_with_files(
        &self,
        user: &str,
        payload: &Value,
        files: &[FileUpload],
    ) -> Result<Message> {
        let payload = with_field(payload, "recipient_user_id", user)?;
        let body = |req| form_body(req, &payload, files, |_| "files".into());
        Self::decode(self.send(Method::POST, "/bot/dm", body).await?).await
    }

    /// Sends a DM with files to an existing DM channel.
    pub async fn create_dm_message_to_channel_with_files(
        &self,
        channel: &str,
        payload: &Value,
        files: &[FileUpload],
    ) -> Result<Message> {
        let path = format!("/bot/dm/{}", seg(channel));
        let body = |req| form_body(req, payload, files, |_| "files".into());
        Self::decode(self.send(Method::POST, &path, body).await?).await
    }

    /// Sends the initial response to an interaction.
    pub async fn create_interaction_response(
        &self,
        interaction: &Interaction,
        kind: InteractionResponseType,
        data: Option<&Value>,
    ) -> Result<()> {
        let mut body = serde_json::json!({ "type": kind as u8 });
        if let Some(data) = data {
            body["data"] = data.clone();
        }
        self.request_empty(
            Method::POST,
            &format!(
                "/interactions/{}/{}/callback",
                seg(&interaction.id),
                seg(&interaction.token)
            ),
            Some(&body),
        )
        .await
    }

    /// Buys time: acknowledges the interaction so you can answer it later with
    /// `edit_interaction_response`.
    pub async fn defer_interaction(
        &self,
        interaction: &Interaction,
        ephemeral: bool,
    ) -> Result<()> {
        let data = ephemeral.then(|| serde_json::json!({ "flags": EPHEMERAL }));
        self.create_interaction_response(
            interaction,
            InteractionResponseType::DeferredChannelMessage,
            data.as_ref(),
        )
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
        let object = body.as_object_mut().ok_or_else(|| {
            Error::Configuration("interaction response payload must be a JSON object".into())
        })?;

        if ephemeral {
            let flags = object.get("flags").and_then(Value::as_u64).unwrap_or(0);
            object.insert("flags".into(), (flags | u64::from(EPHEMERAL)).into());
        } else if let (Some(guild), Some(channel)) =
            (&interaction.guild_id, &interaction.channel_id)
        {
            // As in the official SDK: a public deferred response has no message to edit
            // yet, so Jubbio matches a new channel message by its interaction ID.
            object.insert("interaction_id".into(), interaction.id.as_str().into());
            return self
                .request_empty(
                    Method::POST,
                    &format!(
                        "/bot/guilds/{}/channels/{}/messages",
                        seg(guild),
                        seg(channel)
                    ),
                    Some(&body),
                )
                .await;
        }

        self.request_empty(
            Method::PATCH,
            &format!("{}/messages/@original", interaction_webhook(interaction)),
            Some(&body),
        )
        .await
    }

    pub async fn delete_interaction_response(&self, interaction: &Interaction) -> Result<()> {
        self.request_empty::<Value>(
            Method::DELETE,
            &format!("{}/messages/@original", interaction_webhook(interaction)),
            None,
        )
        .await
    }

    /// Sends another message after the initial response.
    pub async fn create_followup(&self, interaction: &Interaction, payload: &Value) -> Result<()> {
        self.request_empty(
            Method::POST,
            &interaction_webhook(interaction),
            Some(payload),
        )
        .await
    }

    /// Sends another message with files after the initial response.
    pub async fn create_followup_with_files(
        &self,
        interaction: &Interaction,
        payload: &Value,
        files: &[FileUpload],
    ) -> Result<()> {
        let path = interaction_webhook(interaction);
        let body = |req| form_body(req, payload, files, |index| format!("files[{index}]"));
        self.send_empty(Method::POST, &path, body).await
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
            .await
            .map(drop)
    }

    /// Replaces all global commands with these.
    pub async fn register_global_commands(&self, commands: &Value) -> Result<Value> {
        let app_id = self.application_id()?;
        self.request(
            Method::PUT,
            &format!("/applications/{}/commands", seg(app_id)),
            Some(commands),
        )
        .await
    }

    /// Replaces all of a server's commands with these.
    pub async fn register_guild_commands(&self, guild: &str, commands: &Value) -> Result<Value> {
        let app_id = self.application_id()?;
        self.request(
            Method::PUT,
            &format!(
                "/applications/{}/guilds/{}/commands",
                seg(app_id),
                seg(guild)
            ),
            Some(commands),
        )
        .await
    }

    /// Adds one global command and keeps the others.
    pub async fn create_global_command(&self, command: &Value) -> Result<Value> {
        let path = format!("/applications/{}/commands", seg(self.application_id()?));
        self.request(Method::POST, &path, Some(command)).await
    }

    /// Adds one command to a server and keeps its other commands.
    pub async fn create_guild_command(&self, guild: &str, command: &Value) -> Result<Value> {
        let path = self.guild_commands_path(guild)?;
        self.request(Method::POST, &path, Some(command)).await
    }

    pub async fn get_global_commands(&self) -> Result<Value> {
        let path = format!("/applications/{}/commands", seg(self.application_id()?));
        self.request(Method::GET, &path, None::<&Value>).await
    }

    pub async fn get_guild_commands(&self, guild: &str) -> Result<Value> {
        let path = self.guild_commands_path(guild)?;
        self.request(Method::GET, &path, None::<&Value>).await
    }

    pub async fn delete_guild_command(&self, guild: &str, command: &str) -> Result<()> {
        let path = format!("{}/{}", self.guild_commands_path(guild)?, seg(command));
        self.request_empty::<Value>(Method::DELETE, &path, None)
            .await
    }

    fn guild_commands_path(&self, guild: &str) -> Result<String> {
        Ok(format!(
            "/applications/{}/guilds/{}/commands",
            seg(self.application_id()?),
            seg(guild)
        ))
    }

    pub async fn delete_global_command(&self, command: &str) -> Result<()> {
        let app_id = self.application_id()?;
        self.request_empty::<Value>(
            Method::DELETE,
            &format!("/applications/{}/commands/{}", seg(app_id), seg(command)),
            None,
        )
        .await
    }
}

fn json_body<B: Serialize>(
    body: Option<&B>,
) -> impl Fn(RequestBuilder) -> Result<RequestBuilder> + '_ {
    move |req| {
        Ok(match body {
            Some(payload) => req.json(payload),
            None => req,
        })
    }
}

/// Encodes a message payload and files as the multipart form Jubbio expects: plain
/// text for strings, JSON for everything else.
fn form_body(
    req: RequestBuilder,
    payload: &Value,
    files: &[FileUpload],
    file_field: impl Fn(usize) -> String,
) -> Result<RequestBuilder> {
    let object = payload
        .as_object()
        .ok_or_else(|| Error::Configuration("message payload must be a JSON object".into()))?;
    let mut form = Form::new();

    for (name, value) in object {
        form = match (name.as_str(), value) {
            (_, Value::Null) => form,
            // Forms name the replied-to message directly.
            ("message_reference", value) => match value["message_id"].as_str() {
                Some(id) => form.text("reply_to_id", id.to_owned()),
                None => {
                    return Err(Error::Configuration(
                        "message_reference needs a string message_id".into(),
                    ))
                }
            },
            (_, Value::String(text)) => form.text(name.clone(), text.clone()),
            (_, value) => form.text(name.clone(), value.to_string()),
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

fn with_field(payload: &Value, name: &str, value: &str) -> Result<Value> {
    let mut payload = payload.clone();
    payload
        .as_object_mut()
        .ok_or_else(|| Error::Configuration("message payload must be a JSON object".into()))?
        .insert(name.to_owned(), value.into());
    Ok(payload)
}

fn reaction_path(guild: &str, channel: &str, message: &str, emoji: &str) -> String {
    format!(
        "/bot/guilds/{}/channels/{}/messages/{}/reactions/{}/@me",
        seg(guild),
        seg(channel),
        seg(message),
        seg(emoji)
    )
}

fn interaction_webhook(interaction: &Interaction) -> String {
    format!(
        "/interactions/webhooks/{}/{}",
        seg(&interaction.application_id),
        seg(&interaction.token)
    )
}

/// Groups paths that differ only in numeric IDs, as the official SDK does.
fn rate_limit_route(method: &Method, path: &str) -> String {
    let path = path.split('?').next().unwrap_or_default();
    let segments: Vec<&str> = path
        .split('/')
        .map(|segment| {
            let numeric = !segment.is_empty() && segment.bytes().all(|b| b.is_ascii_digit());
            if numeric {
                ":id"
            } else {
                segment
            }
        })
        .collect();
    format!("{method} {}", segments.join("/"))
}

/// Reads whether a 429 response is global and how long to wait (one second if unknown).
fn parse_rate_limit(headers: &header::HeaderMap, body: &str) -> (bool, Duration) {
    let body: Value = serde_json::from_str(body).unwrap_or_default();
    let header = |name: &str| headers.get(name).and_then(|value| value.to_str().ok());

    let global = body["global"] == true || header("x-ratelimit-global") == Some("true");
    let wait = body["retry_after"]
        .as_f64()
        .or_else(|| header("retry-after")?.trim().parse().ok())
        .and_then(|seconds| Duration::try_from_secs_f64(seconds).ok())
        .unwrap_or(Duration::from_secs(1))
        .clamp(Duration::from_millis(10), Duration::from_secs(24 * 60 * 60));
    (global, wait)
}

/// Percent-encodes one path segment so user-provided values cannot alter the
/// URL path structure.
pub(crate) fn seg(input: &str) -> String {
    // Dot-only segments are special to URL parsers and must be escaped too.
    let escape_dots = input == "." || input == "..";
    let mut encoded = String::with_capacity(input.len());

    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'~' => {
                encoded.push(byte as char);
            }
            b'.' if !escape_dots => encoded.push('.'),
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }

    encoded
}

#[cfg(test)]
mod tests {
    use super::seg;

    #[test]
    fn path_segments_encode_reserved_characters() {
        assert_eq!(seg("123456"), "123456");
        assert_eq!(seg("a/b"), "a%2Fb");
        assert_eq!(seg("../x"), "..%2Fx");
        assert_eq!(seg("."), "%2E");
        assert_eq!(seg(".."), "%2E%2E");
        assert_eq!(seg("👍"), "%F0%9F%91%8D");
        assert_eq!(seg("a?b#c"), "a%3Fb%23c");
    }
}
