//! What every window shares: caches of the engine's data, settings, and changes on their way to the
//! server.
//!
//! Each file holds one kind: its state, how it is read from the engine, and what a control calls to
//! change it. Values are read straight from [`Data`]; they are changed only by the functions here, so
//! that every window shows the same.

pub mod account_settings;
pub mod accounts;
pub mod ai;
pub mod app_settings;
pub mod index;
pub mod label_names;
pub mod label_rows;
pub mod labels;
pub mod pending;
pub mod scheduled;
pub mod summaries;
pub mod templates;
pub mod theme;
pub mod trusted_senders;
pub mod unread;
pub mod updates;
pub mod writing_styles;

use crate::ui::Ui;

#[derive(Default)]
pub struct Data {
    pub accounts: accounts::Accounts,
    pub account_settings: account_settings::AllAccountSettings,
    pub ai: ai::Ai,
    pub app_settings: app_settings::Settings,
    pub index: index::Index,
    pub labels: labels::Labels,
    pub pending: pending::Pending,
    pub scheduled: scheduled::Attention,
    pub summaries: summaries::Summaries,
    pub templates: templates::Templates,
    pub trusted_senders: trusted_senders::TrustedSenders,
    pub unread: unread::Unread,
    pub updates: updates::Updates,
    pub writing_styles: writing_styles::WritingStyles,
}

/// Reads what does not depend on an account being connected.
pub(crate) fn load_app(ui: &mut Ui) {
    index::load(ui);
    updates::load(ui);
}

/// Reads what the screens behind the login need. Once, when the first account is there.
pub(crate) fn load_mail(ui: &mut Ui) {
    account_settings::load(ui);
    ai::load(ui);
    templates::load(ui);
    trusted_senders::load(ui);
    writing_styles::load(ui);
}
