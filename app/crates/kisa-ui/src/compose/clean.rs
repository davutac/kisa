//! Cleaning a draft up with AI, and the versions it goes through.
//!
//! The first cleaning keeps what the user wrote as "Original". A version that comes back is put into
//! the form only if nothing was changed or chosen since it was asked for; else it waits in the strip.

use super::ai_model;
use super::letter::{Letter, Message, letter, letter_for, letter_mut};
use crate::ui::Ui;
use kisa_contracts::{AiCleanedDraft, AiCleanupRequest};
use kisa_kit::ui::toast::{Toast, ToastKind};
use kisa_shared::subject::truncate_subject;
use std::borrow::Cow;

/// "Original", or the number of a cleaning.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum VersionId {
    Original,
    Clean(u32),
}

pub(crate) struct Version {
    pub id: VersionId,
    pub is_loading: bool,
    subject: String,
    body: String,
}

impl Version {
    pub fn label(&self) -> String {
        match self.id {
            VersionId::Original => "Original".to_owned(),
            VersionId::Clean(number) => format!("#{number} Clean"),
        }
    }
}

#[derive(Default)]
pub(crate) struct Clean {
    versions: Vec<Version>,
    selected: Option<Selected>,
    running: usize,
}

/// The version in the form, and the form's text right after it was put there. An edit away from that
/// text makes it nobody's version.
struct Selected {
    id: VersionId,
    subject: String,
    body: String,
}

impl Clean {
    pub fn is_running(&self) -> bool {
        self.running > 0
    }

    /// The versions of the strip: none until a cleaning was asked for.
    pub fn versions(&self) -> &[Version] {
        &self.versions
    }

    pub fn selected(&self) -> Option<VersionId> {
        self.selected.as_ref().map(|selected| selected.id)
    }

    pub fn edited(&mut self, subject: &str, body: &str) {
        self.selected
            .take_if(|selected| selected.subject != subject || selected.body != body);
    }

    pub fn reset(&mut self) {
        self.versions.clear();
        self.selected = None;
    }

    /// The original alone is no history.
    fn reset_if_only_original(&mut self) {
        if self
            .versions
            .iter()
            .all(|version| version.id == VersionId::Original)
        {
            self.reset();
        }
    }
}

fn cleaned_up(message: Message) -> &'static str {
    match message {
        Message::New => "Draft cleaned up",
        Message::Reply(_) => "Reply cleaned up",
    }
}

pub(crate) fn can_clean(ui: &Ui, message: Message) -> bool {
    let Some(letter) = letter(ui, message.into()) else {
        return false;
    };
    let has_text = match message {
        Message::New => !letter.has_blank_subject() || !letter.shown().is_empty,
        Message::Reply(_) => !letter.shown().is_empty,
    };
    has_text && letter.work.is_none() && ai_model::selection(&ui.data.ai).is_some()
}

pub(crate) fn clean(ui: &mut Ui, message: Message) {
    if !can_clean(ui, message) {
        return;
    }
    let model = ai_model::selection(&ui.data.ai);
    let letter = letter_mut(ui, message.into());
    let stamp = letter.stamp();
    let subject = letter.subject.text.clone();
    let body = letter.body.value().html;
    let history = &mut letter.clean;
    if history.versions.is_empty() {
        history.versions.push(Version {
            id: VersionId::Original,
            is_loading: false,
            subject: subject.clone(),
            body: body.clone(),
        });
        history.selected = Some(Selected {
            id: VersionId::Original,
            subject: subject.clone(),
            body: body.clone(),
        });
    }
    let last = history
        .versions
        .iter()
        .filter_map(|version| match version.id {
            VersionId::Original => None,
            VersionId::Clean(number) => Some(number),
        });
    let id = VersionId::Clean(last.max().unwrap_or(0) + 1);
    history.versions.push(Version {
        id,
        is_loading: true,
        subject: subject.clone(),
        body: body.clone(),
    });
    history.running += 1;
    let was_selected = history.selected();

    let request = AiCleanupRequest {
        body: body.clone(),
        instructions: None,
        model,
        subject: subject.clone(),
    };
    ui.ask(
        message.win(),
        |service, done| service.cleanup_email_draft(request, done),
        move |ui, reply, tx| {
            // Another draft is in the form by now, or none.
            let Some(letter) = letter_for(ui, message.into(), stamp) else {
                return;
            };
            letter.clean.running -= 1;
            let cleaned = match reply {
                Ok(cleaned) => cleaned,
                Err(error) => {
                    let versions = &mut letter.clean.versions;
                    versions.retain(|version| version.id != id || !version.is_loading);
                    letter.clean.reset_if_only_original();
                    tx.animated();
                    ui.show_error(message.win(), error.message(), tx);
                    return;
                }
            };
            let is_unchanged = letter.clean.selected() == was_selected
                && letter.subject.text == subject
                && letter.body.value().html == body;
            let Some(is_newest) = finish(&mut letter.clean, id, cleaned) else {
                // Dismissed meanwhile.
                return;
            };
            let said = if is_newest && is_unchanged {
                put(letter, message, id);
                cleaned_up(message)
            } else {
                "Clean version ready"
            };
            ui.toast(message.win(), Toast::new(ToastKind::Success, said), tx);
        },
    );
}

/// Fills in a version that was loading, and says whether it is the newest.
fn finish(clean: &mut Clean, id: VersionId, cleaned: AiCleanedDraft) -> Option<bool> {
    let is_newest = clean.versions.last().is_some_and(|last| last.id == id);
    let version = clean
        .versions
        .iter_mut()
        .find(|version| version.id == id && version.is_loading)?;
    version.is_loading = false;
    version.body = cleaned.body;
    version.subject = truncate_subject(Cow::Owned(cleaned.subject)).into_owned();
    Some(is_newest)
}

/// Shows a version in the form. The editor's undo takes it back.
fn put(letter: &mut Letter, message: Message, id: VersionId) {
    let Some(version) = letter
        .clean
        .versions
        .iter()
        .find(|version| version.id == id)
    else {
        return;
    };
    let (subject, body) = (version.subject.clone(), version.body.clone());
    // Before the text, which would deselect the version it leaves.
    letter.clean.selected = None;
    letter.edit_body(|doc| doc.replace_content(&body));
    // A reply has its conversation's subject.
    if message == Message::New {
        letter.put_subject(&subject);
    }
    letter.clean.selected = Some(Selected {
        id,
        subject: letter.subject.text.clone(),
        body: letter.shown().html.clone(),
    });
}

pub(crate) fn select(ui: &mut Ui, message: Message, id: VersionId) {
    let letter = letter_mut(ui, message.into());
    let is_ready = letter
        .clean
        .versions
        .iter()
        .any(|version| version.id == id && !version.is_loading);
    if letter.work.is_none() && is_ready {
        put(letter, message, id);
    }
}

/// Takes a version out of the strip. The one in the form gives way to the last ready one before it.
pub(crate) fn dismiss(ui: &mut Ui, message: Message, id: VersionId) {
    let letter = letter_mut(ui, message.into());
    if letter.work.is_some() || id == VersionId::Original {
        return;
    }
    let versions = &mut letter.clean.versions;
    let Some(at) = versions.iter().position(|version| version.id == id) else {
        return;
    };
    versions.remove(at);
    let before = versions[..at]
        .iter()
        .rev()
        .find(|version| !version.is_loading)
        .map(|version| version.id);
    if letter.clean.selected() == Some(id)
        && let Some(before) = before
    {
        put(letter, message, before);
    }
    letter.clean.reset_if_only_original();
}
