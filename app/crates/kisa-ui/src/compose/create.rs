//! Letting AI write the text: a reply from its conversation, a new email from the user's notes.

use super::ai_model;
use super::letter::{Message, Place, letter, letter_mut};
use super::versions::{self, Asked, Outcome, Source};
use crate::reply;
use crate::ui::Ui;
use kisa_contracts::{
    AiEmailRequest, AiReplyRequest, AiWrittenDraft, DraftKind, Reply, WritingStyle, WritingStyleId,
};
use kisa_text::whitespace::trim;
use rune::{TextEdit, Tx};
use std::borrow::Cow;

/// The choice that leaves the style to AI.
pub(super) const AUTO: &str = "Auto";

/// The panel that asks what the text should say. What was asked for stays in it, to be tried again in
/// another style.
pub(crate) struct Create {
    pub is_open: bool,
    pub notes: TextEdit,
    /// `None` lets AI choose the one that fits. See [`chosen_style`].
    pub style: Option<WritingStyleId>,
    /// The notes that a text was last written from.
    used: String,
    /// Why there is no text, until the next try.
    pub error: Option<String>,
}

/// What a closed conversation keeps of its panel.
pub(crate) struct Kept {
    notes: String,
    style: Option<WritingStyleId>,
    used: String,
}

impl Create {
    /// `None` without notes.
    pub fn keep(&self) -> Option<Kept> {
        (!trim(&self.notes.text).is_empty()).then(|| Kept {
            notes: self.notes.text.clone(),
            style: self.style.clone(),
            used: self.used.clone(),
        })
    }

    /// Open if the notes still wait for a text, so that they are found again.
    pub fn restored(kept: Kept) -> Self {
        let mut create = Self {
            is_open: false,
            notes: TextEdit::new(kept.notes),
            style: kept.style,
            used: kept.used,
            error: None,
        };
        create.is_open = create.has_unused_notes();
        create
    }

    /// There are notes that no text was written from. No draft keeps them.
    pub fn has_unused_notes(&self) -> bool {
        let notes = trim(&self.notes.text);
        !notes.is_empty() && notes != self.used
    }
}

impl Default for Create {
    fn default() -> Self {
        Self {
            is_open: false,
            notes: TextEdit::new(""),
            style: None,
            used: String::new(),
            error: None,
        }
    }
}

pub(super) fn panel_key(message: Message) -> String {
    Place::from(message).key("create-panel")
}

/// The key of the field for the notes.
pub(super) fn notes_key(message: Message) -> String {
    Place::from(message).key("notes")
}

/// Whether AI could write here now, so that asking what makes sense.
pub(crate) fn can_ask(ui: &Ui, message: Message) -> bool {
    let Some(letter) = letter(ui, message.into()) else {
        return false;
    };
    let has_place = match message {
        Message::New => true,
        Message::Reply(win) => reply::has_draft(ui, win) && letter.kind() != DraftKind::Forward,
    };
    has_place && letter.work.is_none() && ai_model::selection(&ui.data.ai).is_some()
}

/// The panel is on screen. The keys that send then belong to it, and must not send the message.
pub(crate) fn is_asking(ui: &Ui, message: Message) -> bool {
    letter(ui, message.into()).is_some_and(|letter| letter.create.is_open) && can_ask(ui, message)
}

/// AI is writing, which the panel shows while it is open.
pub(super) fn is_creating(ui: &Ui, message: Message) -> bool {
    letter(ui, message.into()).is_some_and(|it| it.versions.being_created().is_some())
}

/// One text at a time. A reply can do without notes, since it has its conversation.
pub(crate) fn can_create(ui: &Ui, message: Message) -> bool {
    let has_notes =
        letter(ui, message.into()).is_some_and(|it| !trim(&it.create.notes.text).is_empty());
    (has_notes || message != Message::New) && can_ask(ui, message) && !is_creating(ui, message)
}

/// Opens the panel with the caret in it, or closes it.
pub(crate) fn toggle(ui: &mut Ui, message: Message, tx: &mut Tx) {
    if is_asking(ui, message) {
        close(ui, message, tx);
    } else if can_ask(ui, message) {
        letter_mut(ui, message.into()).create.is_open = true;
        tx.focus(notes_key(message), true);
    }
}

/// Closes the panel and goes back to the text. The notes stay, and AI goes on if it is writing.
pub(crate) fn close(ui: &mut Ui, message: Message, tx: &mut Tx) {
    let create = &mut letter_mut(ui, message.into()).create;
    create.is_open = false;
    create.error = None;
    tx.focus(Place::from(message).body_key(), false);
}

/// Gives up the text that AI is writing.
pub(super) fn stop(ui: &mut Ui, message: Message, tx: &mut Tx) {
    if let Some(id) = letter_mut(ui, message.into()).versions.being_created() {
        versions::dismiss(ui, message, id, tx);
        tx.focus(notes_key(message), false);
    }
}

/// The panel stays until the text is there.
pub(crate) fn create(ui: &mut Ui, message: Message) {
    if !can_create(ui, message) {
        return;
    }
    match message {
        Message::New => create_email(ui),
        Message::Reply(win) => {
            let Some(key) = ui.reader(win).map(|reader| reader.key().clone()) else {
                return;
            };
            let (notes, style, asked) = begin(ui, message, false);
            let request = AiReplyRequest {
                key,
                instructions: Some(notes.clone()).filter(|notes| !notes.is_empty()),
                model: ai_model::selection(&ui.data.ai),
                style,
            };
            ui.ask(
                win,
                |service, done| service.generate_email_reply(request, done),
                move |ui, reply, tx| {
                    // A reply has its conversation's subject.
                    let subject = asked.subject.clone();
                    let reply = reply.map(|written| AiWrittenDraft {
                        body: written.body,
                        style: written.style,
                        subject,
                    });
                    answered(ui, message, &asked, notes, reply, tx);
                },
            );
        }
    }
}

fn create_email(ui: &mut Ui) {
    let message = Message::New;
    let letter = letter_mut(ui, message.into());
    let subject = letter.subject.text.clone();
    let names_it = letter.has_blank_subject() || letter.versions.has_named_it(&subject);
    let (notes, style, asked) = begin(ui, message, names_it);
    let request = AiEmailRequest {
        model: ai_model::selection(&ui.data.ai),
        notes: notes.clone(),
        subject: if names_it {
            String::new()
        } else {
            subject.clone()
        },
        style,
    };
    ui.ask(
        message.win(),
        |service, done| service.generate_email(request, done),
        move |ui, reply, tx| {
            let reply = reply.map(|written| AiWrittenDraft {
                // The user's own stays, whatever the model made of it.
                subject: if names_it { written.subject } else { subject },
                ..written
            });
            answered(ui, message, &asked, notes, reply, tx);
        },
    );
}

/// The panel closes over the text it was for. After a failure it is there with the notes, to try again.
fn answered(
    ui: &mut Ui,
    message: Message,
    asked: &Asked,
    notes: String,
    reply: Reply<AiWrittenDraft>,
    tx: &mut Tx,
) {
    match versions::answered(ui, message, asked, reply, None, tx) {
        Outcome::Came => {
            let create = &mut letter_mut(ui, message.into()).create;
            // Notes that were changed meanwhile are for another text.
            let is_done = create.is_open && trim(&create.notes.text) == notes;
            create.used = notes;
            if !is_done {
                return;
            }
            create.is_open = false;
            if tx.focused().is_none() || tx.focus_within(&panel_key(message)) {
                tx.focus(Place::from(message).body_key(), false);
            }
        }
        Outcome::Failed {
            error,
            is_unchanged,
        } => {
            let create = &mut letter_mut(ui, message.into()).create;
            let was_open = std::mem::replace(&mut create.is_open, true);
            create.error = Some(error.message().to_owned());
            if !is_asking(ui, message) {
                // The model went, and the panel with it.
                ui.show_error(message.win(), error.message(), tx);
                return;
            }
            // Only from where the panel left the caret: the user may be writing somewhere else by now.
            let is_waiting = tx.focused() == Some(Place::from(message).body_key());
            if !was_open && is_unchanged && is_waiting {
                tx.focus(notes_key(message), false);
            }
        }
        Outcome::Unwanted => {}
    }
}

/// The style in the panel, unless it was deleted meanwhile.
pub(super) fn chosen_style<'a>(ui: &'a Ui, create: &Create) -> Option<&'a WritingStyle> {
    ui.data.writing_styles.get(create.style.as_ref()?)
}

fn begin(ui: &mut Ui, message: Message, names_it: bool) -> (String, Option<WritingStyleId>, Asked) {
    let style = letter(ui, message.into()).and_then(|it| chosen_style(ui, &it.create));
    let (style, name) = match style {
        Some(style) => (Some(style.id.clone()), Cow::Owned(style.name.clone())),
        None => (None, Cow::Borrowed(AUTO)),
    };
    let letter = letter_mut(ui, message.into());
    let notes = trim(&letter.create.notes.text).to_owned();
    letter.create.error = None;
    let asked = versions::begin(letter, Source::Create { name, names_it });
    (notes, style, asked)
}

/// Puts notes into the panel and opens it, as the user would.
#[cfg(any(test, feature = "scenes"))]
pub(crate) fn jot_down(ui: &mut Ui, message: Message, notes: &str, style: Option<WritingStyleId>) {
    let create = &mut letter_mut(ui, message.into()).create;
    create.is_open = true;
    create.style = style;
    kisa_kit::ui::input::put_text(&mut create.notes, notes);
}
