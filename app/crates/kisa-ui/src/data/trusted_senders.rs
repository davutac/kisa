//! Senders whose remote images may load, per account.

use crate::ui::Ui;
use crate::windows::{MAIN, WindowId};
use kisa_contracts::{AccountId, Reply, TrustedImageSender};

#[derive(Default)]
pub struct TrustedSenders(Vec<TrustedImageSender>);

impl TrustedSenders {
    pub fn is_trusted(&self, account_id: &AccountId, sender: &str) -> bool {
        self.0.iter().any(|trusted| {
            is_same(trusted.account_id.as_str(), account_id.as_str())
                && is_same(&trusted.sender_email, sender)
        })
    }
}

fn is_same(one: &str, other: &str) -> bool {
    one.to_lowercase() == other.to_lowercase()
}

pub(crate) fn load(ui: &Ui) {
    ui.ask(
        MAIN,
        |service, done| service.list_trusted_image_senders(done),
        |ui, reply, _| changed(ui, reply),
    );
}

pub(crate) fn changed(ui: &mut Ui, reply: Reply<Vec<TrustedImageSender>>) {
    if let Ok(senders) = reply {
        ui.data.trusted_senders.0 = senders;
    }
}

/// Remembers a sender. The new list arrives as an event, so images appear in every window.
pub fn trust(ui: &Ui, win: WindowId, sender: TrustedImageSender) {
    ui.ask(
        win,
        |service, done| service.trust_image_sender(sender, done),
        move |ui, reply, tx| {
            if let Err(error) = reply {
                ui.show_error(win, error.message().to_owned(), tx);
            }
        },
    );
}
