//! One account: how its mail goes out, its labels, whether it syncs, and disconnecting it.
//!
//! Everything asked for here names the account the page showed when it was pressed, never the one a
//! late answer finds on screen.

pub(super) mod disconnect;
mod labels;
pub(super) mod name;
pub(super) mod signature;
mod switches;
mod sync;

use super::target::Setting;
use super::{Page, page as shown_page, state};
use crate::shell::provider_icon;
use crate::ui::Ui;
use kisa_contracts::{Account, AccountId};
use kisa_kit::paint::radius;
use kisa_kit::ui::settings::{SettingsRow, settings_page, settings_rows, settings_section};
use kisa_kit::{Look, font};
use rune::{El, TextEdit, col, row, text};

/// What the page shows besides the account itself.
pub(super) struct State {
    name: TextEdit,
    /// The name the field last took over from the engine.
    shown_name: String,
    /// The switches whose change is on its way.
    saving: Vec<Setting>,
    is_syncing_labels: bool,
    is_starting_sync: bool,
    is_disconnecting: bool,
    signature: signature::Editor,
}

impl Default for State {
    fn default() -> Self {
        Self {
            name: TextEdit::new(""),
            shown_name: String::new(),
            saving: Vec::new(),
            is_syncing_labels: false,
            is_starting_sync: false,
            is_disconnecting: false,
            signature: signature::Editor::default(),
        }
    }
}

impl State {
    pub fn is_editing(&self) -> bool {
        self.signature.is_open
    }
}

fn view(ui: &mut Ui) -> &mut State {
    &mut state(ui).view.account
}

/// The account whose page is on screen.
fn shown(ui: &Ui) -> Option<AccountId> {
    match shown_page(ui) {
        Page::Account(account_id) if super::is_open(ui) => Some(account_id.clone()),
        _ => None,
    }
}

pub(super) fn arrived(ui: &mut Ui) {
    *view(ui) = State::default();
    name::follow(ui);
}

pub(super) fn left(ui: &mut Ui) {
    name::save_typed(ui);
}

/// The engine may have new names, or fewer accounts.
pub(super) fn accounts_changed(ui: &mut Ui) {
    name::follow(ui);
}

pub(super) fn page(ui: &Ui, look: Look, account_id: &AccountId, layer: &mut Vec<El>) -> El {
    let Some(account) = ui.data.accounts.get(account_id) else {
        return col();
    };
    signature::dialog(ui, look, account, layer);
    let settings = ui.data.account_settings.of(account_id);
    settings_page([
        header(look, account),
        settings_section(
            look,
            "Mail",
            None,
            settings_rows(
                look,
                [
                    name::row(ui, look, account_id),
                    signature::row(ui, look, &settings),
                    switches::notifications(ui, look, &settings),
                    switches::categorization(ui, look, &settings),
                ],
            ),
        ),
        settings_section(
            look,
            "Labels",
            None,
            settings_rows(
                look,
                [
                    labels::row(ui, look, account_id),
                    switches::system_labels(ui, look, &settings),
                ],
            ),
        ),
        settings_section(
            look,
            "Sync",
            None,
            settings_rows(look, [sync::row(ui, look, account_id)]),
        ),
        settings_rows(look, [disconnect::row(ui, look, account_id)]),
    ])
}

fn header(look: Look, account: &Account) -> El {
    let theme = look.theme;
    let address = account.email().to_owned();
    let title = |words: String| {
        text(words)
            .font(font::semibold(font::SM))
            .color(theme.popover_foreground)
            .truncate()
    };
    let words = col().items_stretch().shrink().min_w(0.0);
    let words = match &account.display_name {
        Some(name) => words.child(title(name.clone())).child(
            text(address)
                .font(font::SM)
                .color(theme.muted_foreground)
                .truncate(),
        ),
        None => words.child(title(address)),
    };
    row()
        .items_center()
        .gap(12.0)
        .min_w(0.0)
        .pl(if look.md { 20.0 } else { 16.0 })
        .child(
            row()
                .w(40.0)
                .h(40.0)
                .center()
                .radius(radius::LG)
                .fill(theme.muted)
                .a11y_hidden()
                .child(provider_icon(
                    look,
                    account.provider,
                    theme.muted_foreground,
                )),
        )
        .child(words)
}

/// A row with a title and a description, to which the caller adds the control.
fn titled(look: Look, title: &str, description: &str) -> SettingsRow {
    SettingsRow::new(look, title).description(look, description)
}
