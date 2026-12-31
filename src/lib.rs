//! An async Rust library for writing Jubbio bots.
//!
//! This is a community project and isn't affiliated with Jubbio.

pub mod builders;
pub mod client;
pub mod collectors;
pub mod commands;
pub mod error;
pub mod events;
mod guilds;
mod interactions;
mod messages;
pub mod models;
pub mod permissions;
#[cfg(feature = "voice")]
mod player;
pub mod rest;
pub mod sharding;
#[cfg(feature = "voice")]
pub mod voice;

#[cfg(feature = "gateway")]
pub mod gateway;

pub use client::{Client, ClientBuilder};
pub use error::{Error, Result};
pub use events::Event;
#[cfg(feature = "gateway")]
pub use gateway::{Gateway, GatewayBuilder, GatewaySender, Intents, VoiceOptions};
pub use models::*;
/// HTTP method for [`RestClient::raw_json`].
pub use reqwest::Method;
pub use rest::RestClient;
