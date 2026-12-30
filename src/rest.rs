use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use reqwest::{header, Method, RequestBuilder, Response, StatusCode};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use tokio::time::{sleep_until, Instant};
use url::Url;

use crate::{Error, Result, User};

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

    pub(crate) fn application_id(&self) -> Result<&str> {
        self.application_id.as_deref().filter(|id| !id.trim().is_empty()).ok_or_else(|| {
            Error::Configuration(
                "application ID is required for slash-command endpoints; set it with ClientBuilder::application_id() or RestClient::set_application_id()".into(),
            )
        })
    }

    /// Sends a request, waiting out rate limits. `add_body` runs for every attempt.
    pub(crate) async fn send(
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

    fn rate_limits(&self) -> MutexGuard<'_, RateLimits> {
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

    pub(crate) async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        self.request(Method::GET, path, None::<&Value>).await
    }

    pub(crate) async fn post<T: DeserializeOwned>(&self, path: &str, body: &Value) -> Result<T> {
        self.request(Method::POST, path, Some(body)).await
    }

    pub(crate) async fn patch<T: DeserializeOwned>(&self, path: &str, body: &Value) -> Result<T> {
        self.request(Method::PATCH, path, Some(body)).await
    }

    pub(crate) async fn put(&self, path: &str) -> Result<()> {
        self.request_empty(Method::PUT, path, None::<&Value>).await
    }

    pub(crate) async fn delete(&self, path: &str) -> Result<()> {
        self.request_empty(Method::DELETE, path, None::<&Value>)
            .await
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
    pub(crate) async fn send_empty(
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
        check_status(response).await?;
        Ok(())
    }

    pub(crate) async fn decode<T: DeserializeOwned>(response: Response) -> Result<T> {
        let response = check_status(response).await?;
        // Some successful API operations return 204 No Content.
        if response.status() == StatusCode::NO_CONTENT {
            return Ok(serde_json::from_value(Value::Null)?);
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

    pub async fn current_user(&self) -> Result<User> {
        self.get("/bot/users/@me").await
    }

    pub async fn get_user(&self, user: &str) -> Result<User> {
        self.get(&format!("/bot/users/{}", seg(user))).await
    }
}

/// Turns an error status into [`Error::Api`].
async fn check_status(response: Response) -> Result<Response> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    Err(Error::Api {
        status: status.as_u16(),
        body: response.text().await.unwrap_or_default(),
    })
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

/// Groups paths that differ only in numeric IDs, as the official SDK does.
fn rate_limit_route(method: &Method, path: &str) -> String {
    let path = path.split('?').next().unwrap_or_default();
    let segments: Vec<&str> = path
        .split('/')
        .map(|segment| {
            if !segment.is_empty() && segment.bytes().all(|b| b.is_ascii_digit()) {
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

/// Joins `/bot/guilds/{guild}` and the escaped segments in `rest`.
pub(crate) fn guild_path(guild: &str, rest: &[&str]) -> String {
    let mut path = format!("/bot/guilds/{}", seg(guild));
    for segment in rest {
        path.push('/');
        path.push_str(&seg(segment));
    }
    path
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
