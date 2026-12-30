use std::ops::BitOr;

use serde::{Serialize, Serializer};

/// A set of permissions. The bits are the same as in `@jubbio/core` 2.0.1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Permissions(pub u64);

macro_rules! permissions {
    ($($name:ident = $bit:literal),* $(,)?) => {
        impl Permissions { $(pub const $name: Self = Self(1 << $bit);)* }
    };
}

permissions! {
    CREATE_INSTANT_INVITE = 0, KICK_MEMBERS = 1, BAN_MEMBERS = 2, ADMINISTRATOR = 3,
    MANAGE_CHANNELS = 4, MANAGE_GUILD = 5, ADD_REACTIONS = 6, VIEW_AUDIT_LOG = 7,
    VIEW_GUILD_INSIGHTS = 8, STREAM = 9, VIEW_CHANNEL = 10, SEND_MESSAGES = 11,
    SEND_TTS_MESSAGES = 12, MANAGE_MESSAGES = 13, EMBED_LINKS = 14, ATTACH_FILES = 15,
    READ_MESSAGE_HISTORY = 16, USE_EXTERNAL_EMOJIS = 17, USE_SLASH_COMMANDS = 18,
    MENTION_EVERYONE = 19, CONNECT = 20, SPEAK = 21, MUTE_MEMBERS = 22, DEAFEN_MEMBERS = 23,
    MOVE_MEMBERS = 24, USE_VAD = 25, CHANGE_CODEC = 26, AUDIO_QUALITY_ADMIN = 27,
    VIDEO_CALL = 28, SHARE_SCREEN = 29, SHARE_CAMERA = 30, CONTROL_QUALITY = 31,
    REQUEST_TO_SPEAK = 32, MANAGE_EVENTS = 33, ADD_MEMBERS = 34, REMOVE_MEMBERS = 35,
    CHANGE_GROUP_ICON = 36, CHANGE_DM_SETTINGS = 37, MANAGE_GROUP = 38, USE_ACTIVITIES = 39,
    MODERATE_MEMBERS = 40, MANAGE_ROLES = 41, MANAGE_EMOJIS = 42, PRIORITY_SPEAKER = 43,
}

impl Permissions {
    pub const fn from_bits(bits: u64) -> Self {
        Self(bits)
    }

    pub const fn bits(self) -> u64 {
        self.0
    }

    /// Whether every bit of `other` is set. Administrators get no special treatment.
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// Whether these permissions allow `other`. Administrators may do everything.
    pub const fn allows(self, other: Self) -> bool {
        self.contains(Self::ADMINISTRATOR) || self.contains(other)
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

/// Written as a decimal string, as Jubbio expects.
impl Serialize for Permissions {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&self.0)
    }
}

impl BitOr for Permissions {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        self.union(other)
    }
}
