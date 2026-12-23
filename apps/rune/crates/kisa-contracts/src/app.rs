//! App-wide settings, theme and startup.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// How long images kept from opened emails last unused. Stored as a number of days, or `null`
/// for ever.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum InlineImageRetention {
    Days30,
    #[default]
    Days90,
    Days365,
    Forever,
}

impl InlineImageRetention {
    pub const ALL: &'static [Self] = &[Self::Days30, Self::Days90, Self::Days365, Self::Forever];

    /// `None` for ever.
    pub const fn days(self) -> Option<u32> {
        match self {
            Self::Days30 => Some(30),
            Self::Days90 => Some(90),
            Self::Days365 => Some(365),
            Self::Forever => None,
        }
    }
}

impl Serialize for InlineImageRetention {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.days().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for InlineImageRetention {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let days = Option::<u32>::deserialize(deserializer)?;
        Self::ALL
            .iter()
            .copied()
            .find(|retention| retention.days() == days)
            .ok_or_else(|| serde::de::Error::custom("unknown image retention"))
    }
}

/// How long a sent message waits before it leaves, so Undo can take it back; `S0` sends at once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum UndoSendSeconds {
    S0,
    S5,
    #[default]
    S10,
    S20,
    S30,
}

impl UndoSendSeconds {
    pub const ALL: &'static [Self] = &[Self::S0, Self::S5, Self::S10, Self::S20, Self::S30];

    pub const fn seconds(self) -> u32 {
        match self {
            Self::S0 => 0,
            Self::S5 => 5,
            Self::S10 => 10,
            Self::S20 => 20,
            Self::S30 => 30,
        }
    }
}

impl Serialize for UndoSendSeconds {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.seconds().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for UndoSendSeconds {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let seconds = u32::deserialize(deserializer)?;
        Self::ALL
            .iter()
            .copied()
            .find(|delay| delay.seconds() == seconds)
            .ok_or_else(|| serde::de::Error::custom("unknown undo delay"))
    }
}

/// The `app-settings.json` file. Fields added after its first version default when absent, so
/// older files keep their other values.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub animations_enabled: bool,
    #[serde(rename = "inlineImageRetentionDays", default)]
    pub inline_image_retention: InlineImageRetention,
    /// Whether choosing a conversation in a list opens it in its own window.
    pub open_threads_in_new_windows: bool,
    /// Whether closing the main window keeps Kisa running in the tray.
    pub run_in_background: bool,
    #[serde(rename = "undoSendSeconds", default)]
    pub undo_send: UndoSendSeconds,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            animations_enabled: true,
            inline_image_retention: InlineImageRetention::default(),
            open_threads_in_new_windows: false,
            run_in_background: true,
            undo_send: UndoSendSeconds::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LoginItemSettings {
    pub open_at_login: bool,
    /// macOS: the user still has to allow it in System Settings.
    pub requires_approval: bool,
}

/// How startup ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartupReply {
    Ready {
        app_settings: AppSettings,
        /// Whether a database from before the mail engine is on disk, so the sign-in screen says
        /// what did not carry over.
        legacy_database_notice: bool,
    },
    Failed {
        message: String,
        reason: Option<String>,
        /// The failure's type name, which decides what the screen offers.
        tag: Option<String>,
    },
}

named_enum! {
    /// The appearance the user chose for the app, its native chrome and message content.
    pub enum AppTheme {
        Dark = "dark",
        Light = "light",
        System = "system",
    }
}

serde_by_name!(AppTheme);

/// What demo mode answers instead of adding an account or importing a database.
pub const DEMO_MODE_REFUSAL: &str =
    "Demo mode shows sample mail only. Start Kisa without --demo to use your own accounts.";

/// What the About section shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppInfo {
    pub version: String,
    pub rune_revision: String,
}
