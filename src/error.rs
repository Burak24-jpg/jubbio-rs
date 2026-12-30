use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("HTTP transport error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("WebSocket error: {0}")]
    WebSocket(String),
    #[error("Jubbio gateway closed the connection ({code}): {reason}")]
    GatewayClosed { code: u64, reason: String },
    #[error("Jubbio API error ({status}): {body}")]
    Api { status: u16, body: String },
    #[error("invalid configuration: {0}")]
    Configuration(String),
    #[error("serialization error: {0}")]
    Serialization(#[from] serde_json::Error),
    #[cfg(feature = "voice")]
    #[error("voice error: {0}")]
    Voice(String),
    #[error("operation is not supported by this SDK build: {0}")]
    Unsupported(&'static str),
}

pub type Result<T> = std::result::Result<T, Error>;
