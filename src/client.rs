use std::time::Duration;

use crate::{Error, RestClient, Result};

const DEFAULT_API: &str = "https://gateway.jubbio.com/api/v1";

pub struct ClientBuilder {
    token: String,
    api_url: String,
    auth_scheme: String,
    timeout: Duration,
    application_id: Option<String>,
}

impl ClientBuilder {
    pub fn new(token: impl Into<String>) -> Self {
        Self {
            token: token.into(),
            api_url: DEFAULT_API.to_owned(),
            auth_scheme: "Bot".to_owned(),
            timeout: Duration::from_secs(20),
            application_id: None,
        }
    }

    pub fn api_url(mut self, value: impl Into<String>) -> Self {
        self.api_url = value.into().trim_end_matches('/').to_owned();
        self
    }

    pub fn authorization_scheme(mut self, value: impl Into<String>) -> Self {
        self.auth_scheme = value.into();
        self
    }

    /// Your application ID. Slash commands need it.
    pub fn application_id(mut self, value: impl Into<String>) -> Self {
        self.application_id = Some(value.into());
        self
    }

    pub fn timeout(mut self, value: Duration) -> Self {
        self.timeout = value;
        self
    }

    pub fn build(self) -> Result<Client> {
        let token = self.token.trim();
        if token.is_empty() {
            return Err(Error::Configuration("bot token is empty".into()));
        }
        // Never echo the token itself in the error.
        if token.chars().any(|c| c.is_control() || !c.is_ascii()) {
            return Err(Error::Configuration(
                "bot token contains an invalid character; it was probably not pasted correctly"
                    .into(),
            ));
        }

        let http = reqwest::Client::builder()
            .timeout(self.timeout)
            .user_agent(concat!("jubbio-rs/", env!("CARGO_PKG_VERSION")))
            .build()?;

        let rest = RestClient::new(
            http,
            self.api_url,
            self.auth_scheme,
            token.to_owned(),
            self.application_id,
        )?;

        Ok(Client { rest })
    }
}

#[derive(Clone)]
pub struct Client {
    pub rest: RestClient,
}

impl Client {
    pub fn builder(token: impl Into<String>) -> ClientBuilder {
        ClientBuilder::new(token)
    }

    /// Sets up a gateway connection for this bot. Call `connect()` on it to start.
    #[cfg(feature = "gateway")]
    pub fn gateway(&self, intents: crate::gateway::Intents) -> crate::gateway::GatewayBuilder {
        crate::gateway::GatewayBuilder::new(self.rest.token(), intents)
    }
}
