//! Server management: channels, members, roles, bans, invites and webhooks.
//!
//! Routes and payloads match `@jubbio/core` 2.0.1. Every `payload` argument is the JSON
//! object Jubbio expects, sent as you pass it unless a method says otherwise.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::Method;
use serde_json::{json, Value};

use crate::{
    rest::{seg, RestClient},
    Ban, Channel, Error, Guild, Member, MemberPage, Message, PermissionOverwrite, Result, Role,
};

const NO_BODY: Option<&Value> = None;

impl RestClient {
    pub async fn get_guild(&self, guild: &str) -> Result<Guild> {
        self.request(Method::GET, &guild_path(guild, &[]), NO_BODY)
            .await
    }

    // ---- Channels ----

    /// Lists the server's channels. Jubbio may group them by category. You get one flat
    /// list here, with each group's ID in its channels' `category_id`.
    pub async fn get_guild_channels(&self, guild: &str) -> Result<Vec<Channel>> {
        let path = guild_path(guild, &["channels"]);
        let entries: Vec<Value> = self.request(Method::GET, &path, NO_BODY).await?;
        let mut channels = Vec::new();

        for mut entry in entries {
            // A group has a `channels` list, a plain channel does not.
            let Some(Value::Array(members)) = entry.get_mut("channels").map(Value::take) else {
                channels.push(serde_json::from_value(entry)?);
                continue;
            };
            let group: Channel = serde_json::from_value(json!({
                "category_id": entry["category_id"]
            }))?;
            for member in members {
                let mut channel: Channel = serde_json::from_value(member)?;
                if channel.category().is_none() {
                    channel.category_id.clone_from(&group.category_id);
                }
                channels.push(channel);
            }
        }
        Ok(channels)
    }

    /// Creates a channel. `payload` needs a `name`; `type` defaults to text and
    /// `category_id` puts it in a category. `permission_overwrites` takes a list of
    /// [`PermissionOverwrite`]. Needs `MANAGE_CHANNELS`.
    pub async fn create_channel(&self, guild: &str, payload: &Value) -> Result<Channel> {
        let mut body = payload.clone();
        let object = body
            .as_object_mut()
            .ok_or_else(|| Error::Configuration("channel payload must be a JSON object".into()))?;
        object.entry("type").or_insert(0.into());
        // Jubbio expects `category_id` here, although channels also report a `parent_id`.
        if let Some(parent) = object.remove("parent_id") {
            object.entry("category_id").or_insert(parent);
        }
        self.request(Method::POST, &guild_path(guild, &["channels"]), Some(&body))
            .await
    }

    /// Changes a channel, for example its `name`, `topic` or `slowmode_seconds`.
    pub async fn edit_channel(
        &self,
        guild: &str,
        channel: &str,
        payload: &Value,
    ) -> Result<Channel> {
        let path = guild_path(guild, &["channels", channel]);
        self.request(Method::PATCH, &path, Some(payload)).await
    }

    /// Deletes a channel and all its messages. This can't be undone.
    pub async fn delete_channel(&self, guild: &str, channel: &str) -> Result<()> {
        let path = guild_path(guild, &["channels", channel]);
        self.request_empty(Method::DELETE, &path, NO_BODY).await
    }

    pub async fn delete_category(&self, guild: &str, category: &str) -> Result<()> {
        let path = guild_path(guild, &["categories", category]);
        self.request_empty(Method::DELETE, &path, NO_BODY).await
    }

    /// Sets what one role or member may do in a channel.
    pub async fn edit_channel_permissions(
        &self,
        channel: &str,
        overwrite: &PermissionOverwrite,
    ) -> Result<()> {
        let path = overwrite_path(channel, &overwrite.id);
        self.request_empty(Method::PUT, &path, Some(overwrite))
            .await
    }

    /// Removes the overwrite of a role or member from a channel.
    pub async fn delete_channel_permission(&self, channel: &str, overwrite: &str) -> Result<()> {
        let path = overwrite_path(channel, overwrite);
        self.request_empty(Method::DELETE, &path, NO_BODY).await
    }

    pub async fn get_pinned_messages(&self, guild: &str, channel: &str) -> Result<Vec<Message>> {
        let path = guild_path(guild, &["channels", channel, "pins"]);
        self.request(Method::GET, &path, NO_BODY).await
    }

    // ---- Members ----

    pub async fn get_member(&self, guild: &str, user: &str) -> Result<Member> {
        let path = guild_path(guild, &["members", user]);
        self.request(Method::GET, &path, NO_BODY).await
    }

    /// Gets one page of up to `limit` (at most 1000) members. Pass the previous page's
    /// `page_info.cursor` to get the next one.
    pub async fn get_members(
        &self,
        guild: &str,
        limit: u16,
        cursor: Option<&str>,
    ) -> Result<MemberPage> {
        let mut path = guild_path(guild, &["members"]);
        path.push_str(&format!("?flat=true&limit={limit}"));
        if let Some(cursor) = cursor {
            path.push_str(&format!("&cursor={}", seg(cursor)));
        }
        self.request(Method::GET, &path, NO_BODY).await
    }

    /// Changes a member: `nick`, `roles` (replaces all), `mute`, `deaf` or `channel_id`.
    pub async fn edit_member(&self, guild: &str, user: &str, payload: &Value) -> Result<Member> {
        let path = guild_path(guild, &["members", user]);
        self.request(Method::PATCH, &path, Some(payload)).await
    }

    /// Stops a member from talking for `duration`. Needs `MODERATE_MEMBERS`.
    pub async fn timeout_member(
        &self,
        guild: &str,
        user: &str,
        duration: Duration,
        reason: Option<&str>,
    ) -> Result<()> {
        let until = SystemTime::now()
            .checked_add(duration)
            .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
            .and_then(iso_timestamp)
            .ok_or_else(|| Error::Configuration("timeout is too long".into()))?;
        let path = guild_path(guild, &["members", user, "timeout"]);
        let body = with_reason(json!({ "until": until }), reason);
        self.request_empty(Method::POST, &path, Some(&body)).await
    }

    pub async fn clear_timeout(&self, guild: &str, user: &str, reason: Option<&str>) -> Result<()> {
        let path = guild_path(guild, &["members", user, "timeout", "clear"]);
        let body = with_reason(json!({}), reason);
        self.request_empty(Method::POST, &path, Some(&body)).await
    }

    /// Kicks a member. They can come back with an invite. Needs `KICK_MEMBERS`.
    pub async fn kick_member(&self, guild: &str, user: &str, reason: Option<&str>) -> Result<()> {
        let path = guild_path(guild, &["members", user]) + &reason_query(reason);
        self.request_empty(Method::DELETE, &path, NO_BODY).await
    }

    /// Bans a user and deletes their messages from the last `delete_messages` (at most
    /// seven days; zero keeps them). Needs `BAN_MEMBERS`.
    pub async fn ban_member(
        &self,
        guild: &str,
        user: &str,
        delete_messages: Duration,
        reason: Option<&str>,
    ) -> Result<()> {
        let body = json!({ "delete_message_seconds": delete_messages.as_secs() });
        let path = guild_path(guild, &["bans", user]);
        self.request_empty(Method::PUT, &path, Some(&with_reason(body, reason)))
            .await
    }

    pub async fn unban_member(&self, guild: &str, user: &str, reason: Option<&str>) -> Result<()> {
        let path = guild_path(guild, &["bans", user]) + &reason_query(reason);
        self.request_empty(Method::DELETE, &path, NO_BODY).await
    }

    pub async fn get_bans(&self, guild: &str) -> Result<Vec<Ban>> {
        self.request(Method::GET, &guild_path(guild, &["bans"]), NO_BODY)
            .await
    }

    /// Gets one ban; fails with a 404 [`Error::Api`] if the user is not banned.
    pub async fn get_ban(&self, guild: &str, user: &str) -> Result<Ban> {
        self.request(Method::GET, &guild_path(guild, &["bans", user]), NO_BODY)
            .await
    }

    // ---- Roles ----

    pub async fn get_roles(&self, guild: &str) -> Result<Vec<Role>> {
        self.request(Method::GET, &guild_path(guild, &["roles"]), NO_BODY)
            .await
    }

    /// Creates a role from `name`, `color`, `hoist`, `mentionable` and `permissions`
    /// (the bits as a string). Needs `MANAGE_ROLES`.
    pub async fn create_role(&self, guild: &str, payload: &Value) -> Result<Role> {
        self.request(Method::POST, &guild_path(guild, &["roles"]), Some(payload))
            .await
    }

    pub async fn edit_role(&self, guild: &str, role: &str, payload: &Value) -> Result<Role> {
        let path = guild_path(guild, &["roles", role]);
        self.request(Method::PATCH, &path, Some(payload)).await
    }

    pub async fn delete_role(&self, guild: &str, role: &str) -> Result<()> {
        let path = guild_path(guild, &["roles", role]);
        self.request_empty(Method::DELETE, &path, NO_BODY).await
    }

    pub async fn add_member_role(
        &self,
        guild: &str,
        user: &str,
        role: &str,
        reason: Option<&str>,
    ) -> Result<()> {
        let path = guild_path(guild, &["members", user, "roles", role]) + &reason_query(reason);
        self.request_empty(Method::PUT, &path, NO_BODY).await
    }

    pub async fn remove_member_role(
        &self,
        guild: &str,
        user: &str,
        role: &str,
        reason: Option<&str>,
    ) -> Result<()> {
        let path = guild_path(guild, &["members", user, "roles", role]) + &reason_query(reason);
        self.request_empty(Method::DELETE, &path, NO_BODY).await
    }

    // ---- Invites, webhooks and the rest ----

    /// Creates an invite; `payload` may set `max_age`, `max_uses`, `temporary` and `unique`.
    pub async fn create_invite(
        &self,
        guild: &str,
        channel: &str,
        payload: &Value,
    ) -> Result<Value> {
        let path = guild_path(guild, &["channels", channel, "invites"]);
        self.request(Method::POST, &path, Some(payload)).await
    }

    pub async fn get_guild_invites(&self, guild: &str) -> Result<Value> {
        self.request(Method::GET, &guild_path(guild, &["invites"]), NO_BODY)
            .await
    }

    pub async fn get_guild_webhooks(&self, guild: &str) -> Result<Value> {
        self.request(Method::GET, &guild_path(guild, &["webhooks"]), NO_BODY)
            .await
    }

    /// Changes a webhook's `name` or `avatar_url`.
    pub async fn edit_webhook(&self, guild: &str, webhook: &str, payload: &Value) -> Result<Value> {
        let path = guild_path(guild, &["webhooks", webhook]);
        self.request(Method::PATCH, &path, Some(payload)).await
    }

    pub async fn delete_webhook(&self, guild: &str, webhook: &str) -> Result<()> {
        let path = guild_path(guild, &["webhooks", webhook]);
        self.request_empty(Method::DELETE, &path, NO_BODY).await
    }

    pub async fn get_emojis(&self, guild: &str) -> Result<Value> {
        self.request(Method::GET, &guild_path(guild, &["emojis"]), NO_BODY)
            .await
    }

    /// Gets the newest `limit` audit log entries, or those before the entry `before`.
    pub async fn get_audit_log(
        &self,
        guild: &str,
        limit: u16,
        before: Option<&str>,
    ) -> Result<Value> {
        let mut path = guild_path(guild, &["audit-logs"]);
        path.push_str(&format!("?limit={limit}"));
        if let Some(before) = before {
            path.push_str(&format!("&before={}", seg(before)));
        }
        self.request(Method::GET, &path, NO_BODY).await
    }
}

fn guild_path(guild: &str, rest: &[&str]) -> String {
    let mut path = format!("/bot/guilds/{}", seg(guild));
    for segment in rest {
        path.push('/');
        path.push_str(&seg(segment));
    }
    path
}

fn overwrite_path(channel: &str, overwrite: &str) -> String {
    format!(
        "/bot/channels/{}/permissions/{}",
        seg(channel),
        seg(overwrite)
    )
}

fn reason_query(reason: Option<&str>) -> String {
    reason.map_or_else(String::new, |reason| format!("?reason={}", seg(reason)))
}

fn with_reason(mut body: Value, reason: Option<&str>) -> Value {
    if let Some(reason) = reason {
        body["reason"] = reason.into();
    }
    body
}

/// Formats a time since the Unix epoch like `2026-01-31T12:00:00Z`; `None` after year 9999.
fn iso_timestamp(since_epoch: Duration) -> Option<String> {
    let secs = since_epoch.as_secs();
    let (mut days, time) = (secs / 86_400, secs % 86_400);

    let mut year = 1970;
    let leap = |year: u64| {
        year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
    };
    while days >= 365 + u64::from(leap(year)) {
        days -= 365 + u64::from(leap(year));
        year += 1;
        if year > 9999 {
            return None;
        }
    }

    let february = 28 + u64::from(leap(year));
    let mut month = 1;
    for length in [31, february, 31, 30, 31, 30, 31, 31, 30, 31, 30] {
        if days < length {
            break;
        }
        days -= length;
        month += 1;
    }

    let (hour, minute, second) = (time / 3600, time / 60 % 60, time % 60);
    let day = days + 1;
    Some(format!(
        "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_handle_leap_years_and_year_ends() {
        let iso = |secs| iso_timestamp(Duration::from_secs(secs)).unwrap();
        assert_eq!(iso(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(iso(1_709_251_199), "2024-02-29T23:59:59Z");
        assert_eq!(iso(1_709_251_200), "2024-03-01T00:00:00Z");
        assert_eq!(iso(1_735_689_599), "2024-12-31T23:59:59Z");
        assert_eq!(iso(1_735_689_600), "2025-01-01T00:00:00Z");
        assert_eq!(iso_timestamp(Duration::MAX), None);
    }
}
