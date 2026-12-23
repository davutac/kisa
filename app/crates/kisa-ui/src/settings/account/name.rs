//! The name an account's mail goes out with.
//!
//! It is saved once typing pauses, and at once when the field loses the focus or the page goes, so
//! nothing typed is lost. What waits to be saved is therefore kept beside the page. The names of an
//! account are saved one at a time, in the order they were typed.

use super::super::rows::{FieldLook, build, field};
use super::super::state;
use super::super::target::Setting;
use super::{shown, titled, view};
use crate::data::accounts;
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{AccountId, DisplayName, MAX_DISPLAY_NAME_LENGTH};
use kisa_kit::Look;
use kisa_kit::ui::input::{Input, put_text};
use rune::{El, Tx, el};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

const PAUSE: Duration = Duration::from_millis(500);

/// The names on their way, by account.
#[derive(Default)]
pub(in crate::settings) struct Names {
    waiting: HashMap<AccountId, String>,
    saving: HashSet<AccountId>,
    /// Counts the changes: only after the last one has typing paused.
    changes: u64,
}

fn stored(ui: &Ui, account_id: &AccountId) -> String {
    let account = ui.data.accounts.get(account_id);
    account
        .and_then(|account| account.display_name.clone())
        .unwrap_or_default()
}

/// What the engine takes: a pasted tab or line break would break the header the name goes into.
fn cleaned(typed: &str) -> String {
    let mut name = String::new();
    for letter in typed.chars() {
        if !letter.is_control() {
            name.push(letter);
        } else if !name.ends_with(' ') {
            name.push(' ');
        }
    }
    let mut left = MAX_DISPLAY_NAME_LENGTH;
    name.trim()
        .chars()
        .take_while(|letter| {
            let fits = letter.len_utf16() <= left;
            left = left.saturating_sub(letter.len_utf16());
            fits
        })
        .collect()
}

/// Shows the name the engine has, unless another one is being typed.
pub(super) fn follow(ui: &mut Ui) {
    let Some(account_id) = shown(ui) else {
        return;
    };
    let stored = stored(ui, &account_id);
    let page = view(ui);
    if page.shown_name != stored {
        if page.name.text == page.shown_name {
            put_text(&mut page.name, stored.clone());
        }
        page.shown_name = stored;
    }
}

fn typed(ui: &mut Ui, account_id: &AccountId) {
    let name = cleaned(&view(ui).name.text);
    let names = &mut state(ui).names;
    names.waiting.insert(account_id.clone(), name);
    names.changes += 1;
    let change = names.changes;
    let account_id = account_id.clone();
    ui.after(MAIN, PAUSE, move |ui, _| {
        if state(ui).names.changes == change {
            save(ui, account_id);
        }
    });
}

/// Saves what was typed on the page, if anything.
pub(in crate::settings) fn save_typed(ui: &mut Ui) {
    if let Some(account_id) = shown(ui) {
        save(ui, account_id);
    }
}

fn save(ui: &mut Ui, account_id: AccountId) {
    if state(ui).names.saving.contains(&account_id) {
        return;
    }
    let Some(name) = state(ui).names.waiting.remove(&account_id) else {
        return;
    };
    if name == stored(ui, &account_id) || !ui.data.accounts.contains(&account_id) {
        return;
    }
    let Ok(name) = DisplayName::new(name) else {
        return;
    };
    state(ui).names.saving.insert(account_id.clone());
    let account = account_id.clone();
    ui.ask(
        MAIN,
        |service, done| service.update_account_name(account, name, done),
        move |ui, reply, tx| {
            state(ui).names.saving.remove(&account_id);
            match reply {
                Ok(list) => accounts::set(ui, list, tx),
                Err(error) => ui.show_error(MAIN, error.message(), tx),
            }
            // Another may have been typed meanwhile.
            save(ui, account_id);
        },
    );
}

#[cfg(test)]
pub(in crate::settings) fn type_name(ui: &mut Ui, name: &str) {
    let account_id = shown(ui).expect("an account's page is on screen");
    view(ui).name = rune::TextEdit::new(name);
    typed(ui, &account_id);
}

pub(super) fn row(ui: &Ui, look: Look, account_id: &AccountId) -> El {
    let description = "Shown as who mail from this account is from. Leave it empty to send with \
                       the address alone.";
    let of = account_id.clone();
    let input = Input::new("account-name", &ui.main().settings.view.account.name)
        .name(format!("Sender name for {account_id}"))
        .description(description)
        .placeholder("No name")
        .on_edit(|ui: &mut Ui| &mut view(ui).name)
        .on_change(move |ui: &mut Ui, _: &mut Tx| typed(ui, &of))
        .on_blur(|ui: &mut Ui, _: &mut Tx| save_typed(ui));
    let field = field(
        look,
        input,
        FieldLook {
            max: MAX_DISPLAY_NAME_LENGTH,
            ..FieldLook::default()
        },
    );
    build(
        ui,
        look,
        Setting::Name,
        titled(look, "Sender name", description).action(el().w(224.0).child(field)),
    )
}
