//! The interface's own preferences: the layout of the sidebar, the unread filter, the theme and the
//! user's shortcuts.
//!
//! They are conveniences. Whatever cannot be read falls back to its default, and a store that cannot
//! write only costs the remembered value. Settings that the engine needs are not here but in
//! `data::app_settings`.

use kisa_contracts::{AccountId, AppTheme};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Text by key. The app gives one that writes a file; scenes and tests use [`MemoryStore`].
/// Neither may block for long: it is called from input handlers.
pub trait PrefsStore {
    fn get(&self, key: &str) -> Option<String>;
    fn set(&mut self, key: &str, value: &str);
    fn remove(&mut self, key: &str);
}

#[derive(Clone, Debug, Default)]
pub struct MemoryStore(BTreeMap<String, String>);

impl PrefsStore for MemoryStore {
    fn get(&self, key: &str) -> Option<String> {
        self.0.get(key).cloned()
    }

    fn set(&mut self, key: &str, value: &str) {
        self.0.insert(key.to_owned(), value.to_owned());
    }

    fn remove(&mut self, key: &str) {
        self.0.remove(key);
    }
}

/// The names under which the TypeScript app keeps the same values, so that they can be taken over.
pub mod keys {
    /// What all but the theme's begin with.
    pub const PREFIX: &str = "kisa.";
    pub const SIDEBAR_OPEN: &str = "kisa.sidebar.open";
    pub const SIDEBAR_WIDTH: &str = "kisa.sidebar.width";
    pub const EXPANDED_SCOPES: &str = "kisa.sidebar.expandedScopes";
    pub const EXPANDED_LABEL_SCOPES: &str = "kisa.sidebar.expandedLabelScopes";
    pub const FAVORITE_LABELS: &str = "kisa.sidebar.favoriteLabels";
    pub const UNREAD_ONLY: &str = "kisa.mailbox.unreadOnly";
    pub const SHORTCUTS: &str = "kisa.shortcuts.v1";
    pub const THEME: &str = "vite-ui-theme";
    /// New here.
    pub const ANSWERED_STYLES: &str = "kisa.writingStyles.offered";
    /// New here: Chromium kept it for the TypeScript app.
    pub const ZOOM_LEVEL: &str = "kisa.zoomLevel";
}

pub const DEFAULT_SIDEBAR_WIDTH: f32 = 264.0;
/// A floor under the measured minimum, which is wherever the sidebar's titlebar strip fits without
/// truncating the app name.
pub const MIN_SIDEBAR_WIDTH: f32 = 160.0;
/// Leaves 500 points for mail at the main window's minimum of 860.
pub const MAX_SIDEBAR_WIDTH: f32 = 360.0;

pub fn clamp_sidebar_width(width: f32) -> f32 {
    width.clamp(MIN_SIDEBAR_WIDTH, MAX_SIDEBAR_WIDTH).round()
}

/// Each step of the zoom level multiplies the size by this, as in Chromium.
const ZOOM_BASE: f32 = 1.2;
/// Half of a level, as Zoom In and Zoom Out move it.
pub const ZOOM_STEP: f32 = 0.5;
/// A quarter to five times the size.
const ZOOM_LEVELS: std::ops::RangeInclusive<f32> = -7.5..=8.5;

/// One account's label, pinned above the accounts in the sidebar.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FavoriteLabel {
    pub account_id: AccountId,
    pub label: String,
}

impl FavoriteLabel {
    /// Matched without regard to case, as the label catalogs are.
    pub fn is_same(&self, other: &Self) -> bool {
        self.account_id == other.account_id
            && crate::data::labels::label_key(&self.label)
                == crate::data::labels::label_key(&other.label)
    }
}

/// The values in use, and the store they are written to as they change.
pub struct Prefs {
    store: Box<dyn PrefsStore>,
    /// What is written about accounts is written only for these. A disconnected account's address
    /// must not outlive it on disk.
    connected: Vec<AccountId>,
    sidebar_open: bool,
    sidebar_width: f32,
    expanded_scopes: BTreeSet<AccountId>,
    expanded_label_scopes: BTreeSet<AccountId>,
    favorite_labels: Vec<FavoriteLabel>,
    unread_only: bool,
    theme: AppTheme,
    zoom_level: f32,
    has_answered_styles: bool,
}

impl Prefs {
    pub fn new(store: Box<dyn PrefsStore>) -> Self {
        let number = |key| {
            store
                .get(key)
                .and_then(|value| value.trim().parse::<f32>().ok())
                .filter(|value| value.is_finite())
        };

        Self {
            sidebar_open: store.get(keys::SIDEBAR_OPEN).as_deref() != Some("false"),
            sidebar_width: number(keys::SIDEBAR_WIDTH)
                .map_or(DEFAULT_SIDEBAR_WIDTH, clamp_sidebar_width),
            expanded_scopes: read_json(&*store, keys::EXPANDED_SCOPES),
            expanded_label_scopes: read_json(&*store, keys::EXPANDED_LABEL_SCOPES),
            favorite_labels: read_json(&*store, keys::FAVORITE_LABELS),
            unread_only: store.get(keys::UNREAD_ONLY).as_deref() == Some("true"),
            theme: store
                .get(keys::THEME)
                .and_then(|value| {
                    AppTheme::ALL
                        .iter()
                        .copied()
                        .find(|theme| theme.as_str() == value)
                })
                .unwrap_or(AppTheme::Dark),
            zoom_level: number(keys::ZOOM_LEVEL).map_or(0.0, |level| {
                level.clamp(*ZOOM_LEVELS.start(), *ZOOM_LEVELS.end())
            }),
            has_answered_styles: store.get(keys::ANSWERED_STYLES).as_deref() == Some("true"),
            connected: Vec::new(),
            store,
        }
    }

    pub fn in_memory() -> Self {
        Self::new(Box::new(MemoryStore::default()))
    }

    pub fn sidebar_open(&self) -> bool {
        self.sidebar_open
    }

    pub fn set_sidebar_open(&mut self, open: bool) {
        self.sidebar_open = open;
        self.write_bool(keys::SIDEBAR_OPEN, open);
    }

    pub fn sidebar_width(&self) -> f32 {
        self.sidebar_width
    }

    pub fn set_sidebar_width(&mut self, width: f32) {
        self.sidebar_width = clamp_sidebar_width(width);
        self.store
            .set(keys::SIDEBAR_WIDTH, &self.sidebar_width.to_string());
    }

    /// Whether an account's row shows its mailboxes. Accounts start closed.
    pub fn is_scope_expanded(&self, account_id: &AccountId) -> bool {
        self.expanded_scopes.contains(account_id)
    }

    pub fn set_scope_expanded(&mut self, account_id: &AccountId, expanded: bool) {
        set_member(&mut self.expanded_scopes, account_id, expanded);
        self.write_accounts();
    }

    /// Whether an account's Labels row shows its labels.
    pub fn are_labels_expanded(&self, account_id: &AccountId) -> bool {
        self.expanded_label_scopes.contains(account_id)
    }

    pub fn set_labels_expanded(&mut self, account_id: &AccountId, expanded: bool) {
        set_member(&mut self.expanded_label_scopes, account_id, expanded);
        self.write_accounts();
    }

    /// The connected accounts' favorites, in the order they were added.
    pub fn favorite_labels(&self) -> impl Iterator<Item = &FavoriteLabel> {
        self.favorite_labels
            .iter()
            .filter(|favorite| self.connected.contains(&favorite.account_id))
    }

    pub fn is_favorite_label(&self, favorite: &FavoriteLabel) -> bool {
        self.favorite_labels
            .iter()
            .any(|other| other.is_same(favorite))
    }

    /// Adds a label to the end of the favorites, or takes it out.
    pub fn toggle_favorite_label(&mut self, favorite: FavoriteLabel) {
        if self.is_favorite_label(&favorite) {
            self.favorite_labels
                .retain(|other| !other.is_same(&favorite));
        } else {
            self.favorite_labels.push(favorite);
        }
        self.write_accounts();
    }

    pub fn unread_only(&self) -> bool {
        self.unread_only
    }

    /// Only the value. `nav::set_unread_only` is what a control calls.
    pub fn set_unread_only(&mut self, unread_only: bool) {
        self.unread_only = unread_only;
        self.write_bool(keys::UNREAD_ONLY, unread_only);
    }

    pub fn theme(&self) -> AppTheme {
        self.theme
    }

    /// Only the value. `data::theme::set` is what a control calls.
    pub fn set_theme(&mut self, theme: AppTheme) {
        self.theme = theme;
        self.store.set(keys::THEME, theme.as_str());
    }

    /// How large everything is drawn, as the View menu sets it. 1 is as designed.
    pub fn zoom(&self) -> f32 {
        ZOOM_BASE.powf(self.zoom_level)
    }

    pub fn zoom_level(&self) -> f32 {
        self.zoom_level
    }

    pub fn set_zoom_level(&mut self, level: f32) {
        self.zoom_level = level.clamp(*ZOOM_LEVELS.start(), *ZOOM_LEVELS.end());
        self.store
            .set(keys::ZOOM_LEVEL, &self.zoom_level.to_string());
    }

    /// Whether the user has answered the offer to learn their writing style, which then does not come back.
    pub fn has_answered_styles(&self) -> bool {
        self.has_answered_styles
    }

    pub fn set_answered_styles(&mut self) {
        self.has_answered_styles = true;
        self.write_bool(keys::ANSWERED_STYLES, true);
    }

    /// The user's shortcuts as `hotkeys::Keymap` stores them.
    pub fn shortcuts(&self) -> Option<String> {
        self.store.get(keys::SHORTCUTS)
    }

    pub fn set_shortcuts(&mut self, stored: Option<&str>) {
        match stored {
            Some(stored) => self.store.set(keys::SHORTCUTS, stored),
            None => self.store.remove(keys::SHORTCUTS),
        }
    }

    /// Called whenever the list of accounts is known anew. What was read about the others is kept
    /// for this session, so that signing in again brings it back.
    pub fn accounts_changed(&mut self, accounts: Vec<AccountId>) {
        self.connected = accounts;
        self.write_accounts();
    }

    fn write_accounts(&mut self) {
        let expanded = |scopes: &BTreeSet<AccountId>| -> Vec<AccountId> {
            self.connected
                .iter()
                .filter(|account| scopes.contains(*account))
                .cloned()
                .collect()
        };
        let scopes = expanded(&self.expanded_scopes);
        let label_scopes = expanded(&self.expanded_label_scopes);
        let favorites: Vec<_> = self.favorite_labels().cloned().collect();

        self.write_json(keys::EXPANDED_SCOPES, &scopes);
        self.write_json(keys::EXPANDED_LABEL_SCOPES, &label_scopes);
        self.write_json(keys::FAVORITE_LABELS, &favorites);
    }

    fn write_bool(&mut self, key: &str, value: bool) {
        self.store.set(key, if value { "true" } else { "false" });
    }

    fn write_json(&mut self, key: &str, value: &impl Serialize) {
        if let Ok(value) = serde_json::to_string(value) {
            self.store.set(key, &value);
        }
    }
}

fn read_json<T: Default + for<'de> Deserialize<'de>>(store: &dyn PrefsStore, key: &str) -> T {
    store
        .get(key)
        .and_then(|value| serde_json::from_str(&value).ok())
        .unwrap_or_default()
}

fn set_member(members: &mut BTreeSet<AccountId>, account_id: &AccountId, member: bool) {
    if member {
        members.insert(account_id.clone());
    } else {
        members.remove(account_id);
    }
}
