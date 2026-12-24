//! Disconnecting an account, which deletes everything this computer has of it.

use super::super::rows::{BUTTON_SIDE, build, quiet};
use super::super::target::Setting;
use super::super::{is_on_page, state};
use super::{titled, view};
use crate::data::accounts;
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::AccountId;
use kisa_kit::Look;
use kisa_kit::spinner::spinner;
use kisa_kit::ui::button::{Button, Size, Variant};
use kisa_kit::ui::confirm::Question;
use kisa_kit::ui::toast::{Toast, ToastKind};
use rune::{El, Tx};

pub(super) fn row(ui: &Ui, look: Look, account_id: &AccountId) -> El {
    let is_busy = ui.main().settings.view.account.is_disconnecting;
    let of = account_id.clone();
    let mut button = Button::new("account-disconnect")
        .label("Disconnect")
        .name(format!("Disconnect {account_id}"))
        .variant(Variant::Destructive)
        .px(BUTTON_SIDE)
        .disabled(is_busy)
        .on_press(quiet(move |ui| ask(ui, of.clone())));
    if is_busy {
        button = button.start(spinner(look, Size::Default.icon()).color(look.theme.destructive));
    }
    build(
        ui,
        look,
        Setting::Disconnect,
        titled(
            look,
            "Disconnect",
            "Sign out and delete everything stored for this account on this device.",
        )
        .action(button.build(look)),
    )
}

/// The question names the account, and the answer goes to that one whatever is on screen by then.
pub(in crate::settings) fn ask(ui: &mut Ui, account_id: AccountId) {
    let question = Question::new("Disconnect account?")
        .subject(account_id.as_str())
        .description(
            "Kisa will sign out, and everything stored for this account on this device will be \
             deleted: saved sign-in, downloaded mail, labels, settings, sync state, scheduled \
             emails, and unresolved delivery evidence. Unsent scheduled emails will no longer be \
             delivered. A scheduled email with an unknown outcome may already have reached the \
             mail server, so check Sent before disconnecting. Nothing will be deleted from the \
             mail server, and you can connect the account again at any time. The app password \
             keeps working until you remove it with your mail provider.",
        )
        .confirm_label("Disconnect")
        .destructive()
        .on_answer(move |ui: &mut Ui, yes, _: &mut Tx| answered(ui, account_id, yes));
    ui.window_mut(MAIN).confirms.ask(question);
}

pub(in crate::settings) fn answered(ui: &mut Ui, account_id: AccountId, yes: bool) {
    if yes {
        disconnect(ui, account_id);
    }
}

fn disconnect(ui: &mut Ui, account_id: AccountId) {
    view(ui).is_disconnecting = true;
    let visit = state(ui).visit;
    let asked = account_id.clone();
    ui.ask(
        MAIN,
        |service, done| service.disconnect_account(asked, done),
        move |ui, reply, tx| {
            if is_on_page(ui, visit) {
                view(ui).is_disconnecting = false;
            }
            match reply {
                Ok(list) => {
                    accounts::set(ui, list, tx);
                    let toast =
                        Toast::new(ToastKind::Success, format!("Disconnected {account_id}"))
                            .description("Its downloaded mail was deleted from this device.");
                    ui.toast(MAIN, toast, tx);
                }
                Err(error) => ui.show_error(MAIN, error.message(), tx),
            }
        },
    );
}
