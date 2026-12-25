//! The styles AI writes in, which all accounts share, and learning them from the mail the user sent.

use super::ai;
use crate::compose::ai_model;
use crate::ui::Ui;
use crate::windows::{MAIN, WindowId};
use kisa_contracts::{
    AccountId, AiProvider, LearnStylesRequest, Reply, SentMailCount, StyleLesson, StyleLessonId,
    WritingStyle, WritingStyleId, WritingStyleInput,
};
use rune::Tx;

#[derive(Default)]
pub struct WritingStyles {
    list: Vec<WritingStyle>,
    is_loaded: bool,
    is_loading: bool,
    error: Option<String>,
    sent: Vec<SentMailCount>,
    /// The learning that is under way. An answer to another one is not waited for.
    learning: Option<StyleLessonId>,
    lessons: u64,
}

impl WritingStyles {
    /// In the order they are shown.
    pub fn all(&self) -> &[WritingStyle] {
        &self.list
    }

    pub fn get(&self, id: &WritingStyleId) -> Option<&WritingStyle> {
        self.list.iter().find(|style| style.id == *id)
    }

    pub fn is_loaded(&self) -> bool {
        self.is_loaded
    }

    pub fn is_loading(&self) -> bool {
        self.is_loading
    }

    /// Why there is no list.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Some are as Kisa came with them, so that they can be rewritten from the user's mail.
    pub fn has_generic(&self) -> bool {
        self.list.iter().any(|style| style.is_generic)
    }

    pub fn is_learning(&self) -> bool {
        self.learning.is_some()
    }

    /// How many sent emails there are to learn from, as of the last [`count_sent`].
    pub fn sent_by(&self, account_id: &AccountId) -> usize {
        let count = self.sent.iter().find(|it| it.account_id == *account_id);
        count.map_or(0, |it| it.count)
    }

    /// The connected accounts with sent mail, as of the last [`count_sent`].
    pub fn senders(&self) -> impl Iterator<Item = &SentMailCount> {
        self.sent.iter().filter(|it| it.count > 0)
    }
}

/// Reads the list, or tries again after a failure.
pub fn load(ui: &mut Ui) {
    let styles = &mut ui.data.writing_styles;
    if std::mem::replace(&mut styles.is_loading, true) {
        return;
    }
    styles.error = None;
    ui.ask(
        MAIN,
        |service, done| service.list_writing_styles(done),
        |ui, reply, _| {
            let styles = &mut ui.data.writing_styles;
            styles.is_loading = false;
            // An event that came first is newer.
            if styles.is_loaded {
                return;
            }
            match reply {
                Ok(list) => {
                    styles.list = list;
                    styles.is_loaded = true;
                    crate::shell::offer_styles(ui);
                }
                Err(error) => styles.error = Some(error.message().to_owned()),
            }
        },
    );
}

pub(crate) fn changed(ui: &mut Ui, list: Vec<WritingStyle>, tx: &mut Tx) {
    let styles = &mut ui.data.writing_styles;
    if styles.is_loaded && styles.list == list {
        tx.live_only();
        return;
    }
    styles.list = list;
    styles.is_loaded = true;
    styles.error = None;
    tx.animated();
}

/// Adds a style or changes one. The event brings the list.
pub fn save(
    ui: &Ui,
    win: WindowId,
    input: WritingStyleInput,
    then: impl FnOnce(&mut Ui, Reply<WritingStyle>, &mut Tx) + Send + 'static,
) {
    ui.ask(
        win,
        |service, done| service.save_writing_style(input, done),
        then,
    );
}

pub fn delete(ui: &Ui, win: WindowId, id: WritingStyleId) {
    ui.ask(
        win,
        |service, done| service.delete_writing_style(id, done),
        move |ui, reply, tx| {
            if let Err(error) = reply {
                ui.show_error(win, error.message(), tx);
            }
        },
    );
}

/// Counts what there is to learn from. A failed count keeps the last one.
pub fn count_sent(ui: &Ui, then: impl FnOnce(&mut Ui, &mut Tx) + Send + 'static) {
    ui.ask(
        MAIN,
        |service, done| service.count_sent_mail(done),
        |ui, reply, tx| {
            if let Ok(sent) = reply {
                ui.data.writing_styles.sent = sent;
            }
            then(ui, tx);
        },
    );
}

/// Lets the chosen model read mail that these accounts sent. The user must have been told so, and what
/// is read, right where they asked for it. `then` is not run once the learning was stopped.
///
/// One at a time: does nothing, and answers `false`, while another is under way.
pub fn learn(
    ui: &mut Ui,
    account_ids: Vec<AccountId>,
    lesson: StyleLesson,
    then: impl FnOnce(&mut Ui, Reply<Vec<WritingStyle>>, &mut Tx) + Send + 'static,
) -> bool {
    let model = ai_model::selection(&ui.data.ai);
    let styles = &mut ui.data.writing_styles;
    if styles.is_learning() || model.is_none() || account_ids.is_empty() {
        return false;
    }
    styles.lessons += 1;
    let id = StyleLessonId(styles.lessons);
    styles.learning = Some(id);
    // Whoever has done it once need not be told that it can be done.
    ui.prefs.set_answered_styles();
    let request = LearnStylesRequest {
        id,
        account_ids,
        lesson,
        model,
    };
    ui.ask(
        MAIN,
        |service, done| service.learn_writing_styles(request, done),
        move |ui, reply, tx| {
            let learning = &mut ui.data.writing_styles.learning;
            if learning.take_if(|it| *it == id).is_some() {
                then(ui, reply, tx);
            }
        },
    );
    true
}

pub fn stop_learning(ui: &mut Ui) {
    if let Some(id) = ui.data.writing_styles.learning.take() {
        ui.ask(
            MAIN,
            move |service, done| service.stop_learning_styles(id, done),
            // One that ended by itself cannot be stopped, and that is as good.
            |_, _, _| {},
        );
    }
}

/// Who would read the mail, to say before it is asked for. `None` without a model to ask.
pub fn reader(ai: &ai::Ai) -> Option<&'static str> {
    Some(match ai_model::selection(ai)?.provider {
        AiProvider::Claude => "Claude",
        AiProvider::Codex => "Codex",
        AiProvider::Opencode => "OpenCode",
    })
}
