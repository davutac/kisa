//! What AI said about conversations. It is kept until the app quits, for every window that
//! shows the conversation, and never saved.

use crate::ui::Ui;
use crate::windows::WindowId;
use kisa_contracts::{AiThreadSummary, EpochMs, MailThread, ThreadKey};
use std::collections::HashMap;

#[derive(Default)]
pub struct Summaries {
    by_thread: HashMap<ThreadKey, Entry>,
    /// Counts what was asked, so that a late answer is not taken for a newer one's.
    asked: u64,
}

#[derive(Default)]
struct Entry {
    /// The number of what is being asked now.
    asking: Option<u64>,
    summary: Option<Summary>,
    is_hidden: bool,
}

pub struct Summary {
    pub said: AiThreadSummary,
    of: Extent,
    /// The user's own, which it was asked for with.
    instructions: String,
}

/// Tells whether mail has come or gone since. Message ids would not do, since moving a message can
/// change its id.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Extent {
    messages: usize,
    latest_at: Option<EpochMs>,
}

impl Extent {
    fn of(thread: &MailThread) -> Self {
        Self {
            messages: thread.messages.len(),
            latest_at: thread.messages.last().map(|message| message.sent_at),
        }
    }
}

impl Summary {
    pub fn is_current(&self, thread: &MailThread) -> bool {
        self.of == Extent::of(thread)
    }

    /// Whether the user has not changed since what summaries are to be like.
    pub fn is_as_instructed(&self, ui: &Ui) -> bool {
        self.instructions == instructions(ui)
    }
}

fn instructions(ui: &Ui) -> &str {
    let settings = ui.data.ai.settings();
    settings.map_or("", |settings| &settings.summary_user_instructions)
}

impl Summaries {
    pub fn is_asking(&self, key: &ThreadKey) -> bool {
        self.by_thread
            .get(key)
            .is_some_and(|entry| entry.asking.is_some())
    }

    /// The conversation's, hidden or not.
    pub fn get(&self, key: &ThreadKey) -> Option<&Summary> {
        self.by_thread.get(key)?.summary.as_ref()
    }

    pub fn is_shown(&self, key: &ThreadKey) -> bool {
        self.by_thread
            .get(key)
            .is_some_and(|entry| entry.summary.is_some() && !entry.is_hidden)
    }
}

pub fn show(ui: &mut Ui, key: &ThreadKey, is_shown: bool) {
    if let Some(entry) = ui.data.summaries.by_thread.get_mut(key) {
        entry.is_hidden = !is_shown;
    }
}

/// Asks for one of the conversation as it is now. The one there is stays until the answer comes.
pub fn ask(ui: &mut Ui, win: WindowId, thread: &MailThread) {
    let key = ThreadKey {
        account_id: thread.account_id.clone(),
        thread_id: thread.thread_id.clone(),
    };
    let instructions = instructions(ui).to_owned();
    let summaries = &mut ui.data.summaries;
    if summaries.is_asking(&key) {
        return;
    }
    summaries.asked += 1;
    let (number, of) = (summaries.asked, Extent::of(thread));
    summaries.by_thread.entry(key.clone()).or_default().asking = Some(number);
    ui.ask(
        win,
        {
            let key = key.clone();
            |service, done| service.summarize_thread(key, done)
        },
        move |ui, reply, tx| {
            let entry = ui.data.summaries.by_thread.get_mut(&key);
            // Its account is gone, and may even be back.
            let Some(entry) = entry.filter(|entry| entry.asking == Some(number)) else {
                tx.live_only();
                return;
            };
            entry.asking = None;
            match reply {
                Ok(said) => {
                    entry.summary = Some(Summary {
                        said,
                        of,
                        instructions,
                    });
                    entry.is_hidden = false;
                    tx.animated();
                }
                Err(error) => ui.show_error(win, error.message(), tx),
            }
        },
    );
}

/// What was said of an account's mail goes with it.
pub(crate) fn accounts_changed(ui: &mut Ui) {
    let accounts = &ui.data.accounts;
    ui.data
        .summaries
        .by_thread
        .retain(|key, _| accounts.contains(&key.account_id));
}
