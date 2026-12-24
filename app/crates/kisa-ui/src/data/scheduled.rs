//! Whether any mail is scheduled, and how much of it needs the user: for the sidebar's Scheduled row
//! and its shortcut. The page itself is in `scheduled`.

use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::ScheduledAttention;

#[derive(Default)]
pub struct Attention {
    state: ScheduledAttention,
    reads: u64,
}

impl Attention {
    /// Over all accounts, whatever the scope is.
    pub fn count(&self) -> u32 {
        self.state.count
    }

    pub fn has_scheduled_mail(&self) -> bool {
        self.state.has_scheduled_mail
    }
}

/// After every change to scheduled mail or to the accounts. A failure keeps the last answer; the
/// page is where errors are shown.
pub(crate) fn reload(ui: &mut Ui) {
    let attention = &mut ui.data.scheduled;
    attention.reads += 1;
    let number = attention.reads;
    let accounts = ui.data.accounts.ids();
    if accounts.is_empty() {
        ui.data.scheduled.state = ScheduledAttention::default();
        return;
    }
    ui.ask(
        MAIN,
        |service, done| service.scheduled_mail_attention_count(accounts, done),
        move |ui, reply, tx| {
            let attention = &mut ui.data.scheduled;
            match reply {
                Ok(state) if number == attention.reads && state != attention.state => {
                    attention.state = state;
                }
                _ => tx.live_only(),
            }
        },
    );
}
