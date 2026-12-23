//! Whether an account's mail is being kept up to date, and signing in again when it cannot be.

use super::super::rows::{BUTTON_SIDE, build, busy_icon, quiet};
use super::super::target::Setting;
use super::super::{is_on_page, state};
use super::{titled, view};
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{AccountId, IndexStatus};
use kisa_kit::Look;
use kisa_kit::icons::lucide::{KEY_ROUND, REFRESH_CW};
use kisa_kit::ui::button::{Button, Variant};
use kisa_kit::ui::confirm::Question;
use kisa_kit::ui::toast::{Toast, ToastKind};
use rune::{El, Tx};

fn description(status: Option<IndexStatus>) -> &'static str {
    match status {
        Some(IndexStatus::Running) => "Downloading and indexing your mail…",
        Some(IndexStatus::Paused) => {
            "Kisa cannot sign in to this account. Sign in again, or select Sync now to try the \
             saved sign-in."
        }
        // The server answers and keeps the account's mail from mail apps: today only Gmail, with
        // All Mail hidden in its settings.
        Some(IndexStatus::Hidden) => {
            "Gmail is not showing All Mail to Kisa, so this account cannot sync. In Gmail's \
             settings, open Labels and turn on \"Show in IMAP\" for All Mail. Kisa keeps checking, \
             or select Sync now."
        }
        Some(IndexStatus::Failed) => {
            "Kisa cannot reach this account's mail server and keeps trying. Select Sync now to try \
             again now."
        }
        Some(IndexStatus::Complete | IndexStatus::Idle) | None => {
            "Kisa keeps this account's mail downloaded, searchable, and up to date on its own."
        }
    }
}

fn status(ui: &Ui, account_id: &AccountId) -> Option<IndexStatus> {
    ui.data.index.of(account_id).map(|progress| progress.status)
}

pub(super) fn row(ui: &Ui, look: Look, account_id: &AccountId) -> El {
    let status = status(ui, account_id);
    let is_busy =
        ui.main().settings.view.account.is_starting_sync || status == Some(IndexStatus::Running);
    let mut row = titled(look, "Mail sync", description(status));
    if status == Some(IndexStatus::Paused) {
        let of = account_id.clone();
        row = row.action(
            Button::new("account-sign-in")
                .label("Sign in again")
                .name(format!("Sign in again for {account_id}"))
                .icon(&KEY_ROUND)
                .px(BUTTON_SIDE)
                .on_press(quiet(move |ui| sign_in_again(ui, of.clone())))
                .build(look),
        );
    }
    let of = account_id.clone();
    let sync = busy_icon(
        look,
        Button::new("account-sync")
            .label("Sync now")
            .name(format!("Sync now for {account_id}"))
            .variant(Variant::Secondary),
        &REFRESH_CW,
        is_busy,
    )
    .disabled(is_busy)
    .on_press(quiet(move |ui| ask(ui, of.clone())))
    .build(look);
    build(ui, look, Setting::MailSync, row.action(sync))
}

/// The engine opens the window that fits the account: a new app password, or Microsoft in the
/// browser.
fn sign_in_again(ui: &mut Ui, account_id: AccountId) {
    ui.ask(
        MAIN,
        |service, done| service.open_account_sign_in(account_id, done),
        |ui, reply, tx| {
            if let Err(error) = reply {
                ui.show_error(MAIN, error.message(), tx);
            }
        },
    );
}

fn ask(ui: &mut Ui, account_id: AccountId) {
    let question = Question::new("Check for new mail now?")
        .subject(account_id.as_str())
        .description(
            "Kisa will check the mail server for new mail and changes now. It already keeps this \
             account up to date on its own, so nothing is downloaded again or deleted.",
        )
        .confirm_label("Sync now")
        .on_answer(move |ui: &mut Ui, yes, _: &mut Tx| {
            if yes {
                start(ui, account_id);
            }
        });
    ui.window_mut(MAIN).confirms.ask(question);
}

fn start(ui: &mut Ui, account_id: AccountId) {
    view(ui).is_starting_sync = true;
    let visit = state(ui).visit;
    ui.ask(
        MAIN,
        |service, done| service.reindex_mail(account_id, done),
        move |ui, reply, tx| {
            if is_on_page(ui, visit) {
                view(ui).is_starting_sync = false;
            }
            match reply {
                Ok(()) => {
                    let toast = Toast::new(ToastKind::Success, "Checking for new mail");
                    ui.toast(MAIN, toast, tx);
                }
                Err(error) => ui.show_error(MAIN, error.message(), tx),
            }
        },
    );
}
