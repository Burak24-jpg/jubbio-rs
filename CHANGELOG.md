# Changelog

## 0.5.0

- Added `commands::Commands`: write one function per slash command, button, menu or modal, and `run` takes care of connecting, registering and calling them.
- Added `commands::Context` with `reply`, `reply_private`, `defer`, `update` and `show_modal`, so you don't have to write the JSON yourself.
- Added `voice::Player` with a queue, pause, resume, skip, stop and volume. `Track::file` plays anything `ffmpeg` can open.
- `CreateMessage` can now be made from text or an embed, and has `embed` and `row` methods.
- Added the `music_bot` example, and `gateway_bot` now uses `Commands`.
- Split the REST code into smaller files. A few error messages are worded differently.

## 0.4.0

- Bots can now connect to the gateway with `Client::gateway`. It handles identify, intents, sharding, heartbeats, reconnects and event dispatch.
- You can reply to interactions, defer them, edit or delete the reply, and follow up.
- When Jubbio answers with HTTP 429, the client waits and retries up to three times.
- Added file uploads for messages, DMs, follow-ups and deferred interactions.
- Added typed events with `GatewayEvent::parse`.
- Added voice behind the `voice` feature: join, leave and play PCM over LiveKit. The old `VoiceManager` stub is gone.
- Fixed `Channel::channel_type` and the user avatar (now `User::avatar_url`), which were always empty.
- `Message::author` is now a `User`.
- Added named permission bits and `Permissions::allows`.
- Added `CreateMessage::flags`. Message fields you leave unset are no longer sent as `null`.
- IDs can now arrive as strings or as numbers.
- Added channel management: list, create, edit, delete and per-channel permissions (`PermissionOverwrite`).
- Added moderation: timeout, kick, ban, unban and the audit log.
- Added member lists and edits, roles, guild info, emojis, pinned messages, `remove_reaction`, invite creation and webhook edits.
- You can now add a single slash command, list commands and delete one from a server. Added `RestClient::set_application_id`.
- Added `Interaction::sender`, `option`, `subcommand`, `custom_id`, `values` and `modal_value`.
- Added `TextInputBuilder`, `action_row`, slash-command options, link buttons and more embed fields.
- `current_user`, `get_user` and `get_member` now return `User` and `Member` instead of raw JSON.
- `Channel::channel_type` now also accepts type names such as `"text"`.
- Added the `ticket_bot` example.
- Added `Error::GatewayClosed`.
- Spaces and line breaks around the bot token are ignored, and a token with invalid characters now gives an error that says so.
- Added the `gateway_bot` example and the missing `check_auth` example.

## 0.3.0

- Corrected bot REST routes to match the Jubbio JavaScript SDK's documented implementation.
- Corrected current-user, user, member, invite, DM, webhook, message, reaction, and pin routes.
- Corrected message-list parsing to handle the API's `{ messages: [...] }` response.
- Corrected slash-command routes to use the application ID and application-scoped endpoints.
- Added `ClientBuilder::application_id`.
- Added safe relative URL construction and path-segment percent encoding.
- Added an authentication-only example that performs a GET request and does not send messages.
- Kept separate DM-channel creation explicitly unsupported instead of calling an unverified route.
