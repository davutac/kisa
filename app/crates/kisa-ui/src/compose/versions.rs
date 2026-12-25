//! The versions that AI makes of a text, created or cleaned up, and going back and forth between them.
//!
//! The first one keeps what the user had as "Original", and what the user made of a version is kept as
//! "Edited" before another text takes its place. A version that comes back is put into the form only if
//! nothing was changed or chosen since it was asked for; else it waits in the strip.

use super::letter::{Letter, Message, letter_for, letter_mut};
use crate::ui::Ui;
use kisa_contracts::{AiWrittenDraft, Reply, UserError};
use kisa_kit::ui::toast::{Toast, ToastKind};
use kisa_shared::subject::truncate_subject;
use kisa_text::whitespace::trim;
use rune::Tx;
use std::borrow::Cow;

/// "Original", or what came after it. The number only tells them apart; people see a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum VersionId {
    Original,
    Made(u32),
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Source {
    Original,
    Create {
        /// That of the style it is written in, which is not known yet if AI chooses.
        name: Cow<'static, str>,
        /// It may name the email, since the user has not.
        names_it: bool,
    },
    Clean,
    /// The user's own text, which began as another version.
    Edited,
}

pub(crate) struct Version {
    pub id: VersionId,
    /// What was asked of AI for it. The number of a version can come again, this does not.
    request: Option<u64>,
    pub is_loading: bool,
    /// There is nothing in it. A blank original is not worth offering; dismissing what AI made goes
    /// back to it.
    pub is_blank: bool,
    /// It came while the user was writing something else, and has not been in the form yet.
    pub is_waiting: bool,
    source: Source,
    /// The how manieth of its name it is.
    turn: usize,
    subject: String,
    body: String,
}

impl Source {
    fn name(&self) -> &str {
        match self {
            Self::Original => "Original",
            Self::Create { name, .. } => name,
            Self::Clean => "Clean",
            Self::Edited => "Edited",
        }
    }
}

impl Version {
    pub fn label(&self) -> String {
        let name = self.source.name();
        if self.turn == 1 {
            name.to_owned()
        } else {
            format!("{name} {}", self.turn)
        }
    }

    /// The label, or what is being done while there is nothing to show yet.
    pub fn progress(&self) -> String {
        match self.source {
            Source::Clean if self.is_loading => "Cleaning…".to_owned(),
            _ if self.is_loading => "Writing…".to_owned(),
            _ => self.label(),
        }
    }

    /// AI is writing it, and not only cleaning a text up.
    pub const fn is_being_created(&self) -> bool {
        self.is_loading && matches!(self.source, Source::Create { .. })
    }
}

#[derive(Default)]
pub(crate) struct Versions {
    all: Vec<Version>,
    selected: Option<Selected>,
    /// How often AI was asked.
    requests: u64,
}

/// The version in the form, and the form's text right after it was put there. An edit away from that
/// text makes it nobody's version.
struct Selected {
    id: VersionId,
    subject: String,
    body: String,
}

impl Versions {
    /// Dismissing a version that is still to come ends the wait for it.
    pub fn is_running(&self) -> bool {
        self.all.iter().any(|version| version.is_loading)
    }

    /// The version that AI is writing.
    pub fn being_created(&self) -> Option<VersionId> {
        let mut all = self.all.iter();
        all.find(|version| version.is_being_created())
            .map(|version| version.id)
    }

    /// The versions of the strip: none until AI was asked for one.
    pub fn all(&self) -> &[Version] {
        &self.all
    }

    pub fn selected(&self) -> Option<VersionId> {
        self.selected.as_ref().map(|selected| selected.id)
    }

    /// Whether AI came up with this subject, so that it may do so again.
    pub fn has_named_it(&self, subject: &str) -> bool {
        self.all.iter().any(|version| {
            !version.is_loading
                && matches!(version.source, Source::Create { names_it: true, .. })
                && trim(&version.subject) == trim(subject)
        })
    }

    pub fn edited(&mut self, subject: &str, body: &str) {
        self.selected
            .take_if(|selected| selected.subject != subject || selected.body != body);
    }

    /// Gives up what is still to come.
    pub fn stop_waiting(&mut self) {
        self.all.retain(|version| !version.is_loading);
        self.reset_if_only_original();
    }

    pub fn reset(&mut self) {
        self.all.clear();
        self.selected = None;
    }

    fn next_id(&self) -> VersionId {
        let numbers = self.all.iter().filter_map(|version| match version.id {
            VersionId::Original => None,
            VersionId::Made(number) => Some(number),
        });
        VersionId::Made(numbers.max().unwrap_or(0) + 1)
    }

    fn next_turn(&self, source: &Source) -> usize {
        let is_namesake = |version: &&Version| version.source.name() == source.name();
        let turns = self.all.iter().filter(is_namesake).map(|it| it.turn);
        turns.max().unwrap_or(0) + 1
    }

    /// AI has chosen the style that this version is written in.
    fn name_after(&mut self, at: usize, style: String) {
        let Source::Create { names_it, .. } = self.all[at].source else {
            return;
        };
        if self.all[at].source.name() == style {
            return;
        }
        let source = Source::Create {
            name: Cow::Owned(style),
            names_it,
        };
        self.all[at].turn = self.next_turn(&source);
        self.all[at].source = source;
    }

    /// The original alone is no history.
    fn reset_if_only_original(&mut self) {
        if self
            .all
            .iter()
            .all(|version| version.id == VersionId::Original)
        {
            self.reset();
        }
    }
}

/// A version that was asked for, and what the form held then.
pub(super) struct Asked {
    request: u64,
    stamp: u64,
    was_selected: Option<VersionId>,
    pub subject: String,
    pub body: String,
}

/// What became of a version that was asked for.
pub(super) enum Outcome {
    /// It is in the form or in the strip.
    Came,
    Failed {
        error: UserError,
        /// The text is as it was when AI was asked.
        is_unchanged: bool,
    },
    /// Nobody waits for it any more.
    Unwanted,
}

/// Adds a version that is still to come. [`answered`] must follow.
pub(super) fn begin(letter: &mut Letter, source: Source) -> Asked {
    let stamp = letter.stamp();
    let subject = letter.subject.text.clone();
    let body = letter.body.value().html;
    if letter.versions.all.is_empty() {
        let is_blank = is_blank(letter);
        let versions = &mut letter.versions;
        versions.all.push(Version {
            id: VersionId::Original,
            request: None,
            is_loading: false,
            is_blank,
            is_waiting: false,
            source: Source::Original,
            turn: 1,
            subject: subject.clone(),
            body: body.clone(),
        });
        versions.selected = Some(Selected {
            id: VersionId::Original,
            subject: subject.clone(),
            body: body.clone(),
        });
    } else {
        keep_edited(letter);
    }
    let versions = &mut letter.versions;
    versions.requests += 1;
    let request = versions.requests;
    versions.all.push(Version {
        id: versions.next_id(),
        request: Some(request),
        is_loading: true,
        is_blank: false,
        is_waiting: false,
        turn: versions.next_turn(&source),
        source,
        subject: subject.clone(),
        body: body.clone(),
    });
    Asked {
        request,
        stamp,
        was_selected: versions.selected(),
        subject,
        body,
    }
}

fn is_blank(letter: &Letter) -> bool {
    letter.has_blank_subject() && letter.shown().is_empty
}

/// Must run before a version takes the place of a text that is in none of them: makes it one.
fn keep_edited(letter: &mut Letter) {
    if letter.versions.all.is_empty() || letter.versions.selected.is_some() {
        return;
    }
    let is_blank = is_blank(letter);
    let subject = letter.subject.text.clone();
    let body = letter.body.value().html;
    let versions = &mut letter.versions;
    // Undo may have led back to one.
    let same = versions
        .all
        .iter()
        .find(|version| !version.is_loading && version.subject == subject && version.body == body);
    let id = match same {
        Some(version) => version.id,
        None if is_blank => return,
        None => {
            let id = versions.next_id();
            versions.all.push(Version {
                id,
                request: None,
                is_loading: false,
                is_blank: false,
                is_waiting: false,
                source: Source::Edited,
                turn: versions.next_turn(&Source::Edited),
                subject: subject.clone(),
                body: body.clone(),
            });
            id
        }
    };
    versions.selected = Some(Selected { id, subject, body });
}

/// The version came, or will not, which is for the caller to say. `done` is said once it is in the form,
/// where that is not plain to see.
pub(super) fn answered(
    ui: &mut Ui,
    message: Message,
    asked: &Asked,
    reply: Reply<AiWrittenDraft>,
    done: Option<&'static str>,
    tx: &mut Tx,
) -> Outcome {
    let style = reply.as_ref().ok().and_then(|it| it.style.as_ref());
    let style = style.and_then(|id| ui.data.writing_styles.get(id));
    let style = style.map(|style| style.name.clone());
    // Another draft is in the form by now, or none.
    let Some(letter) = letter_for(ui, message.into(), asked.stamp) else {
        return Outcome::Unwanted;
    };
    let is_unchanged = letter.versions.selected() == asked.was_selected
        && letter.subject.text == asked.subject
        && letter.body.value().html == asked.body;
    let all = &mut letter.versions.all;
    let is_asked = |version: &Version| version.request == Some(asked.request);
    let Some(at) = all.iter().position(is_asked) else {
        // Dismissed meanwhile.
        return Outcome::Unwanted;
    };
    let written = match reply {
        Ok(written) => written,
        Err(error) => {
            all.remove(at);
            letter.versions.reset_if_only_original();
            tx.animated();
            return Outcome::Failed {
                error,
                is_unchanged,
            };
        }
    };
    if let Some(style) = style {
        letter.versions.name_after(at, style);
    }
    let all = &mut letter.versions.all;
    let is_newest = at + 1 == all.len();
    let version = &mut all[at];
    let id = version.id;
    version.is_loading = false;
    version.body = written.body;
    version.subject = truncate_subject(Cow::Owned(written.subject)).into_owned();
    let is_shown = is_newest && is_unchanged;
    version.is_waiting = !is_shown;
    tx.animated();
    if is_shown {
        put(letter, message, id);
    }
    let said = if is_shown {
        super::edited(ui, message, tx);
        done
    } else {
        Some("New version ready")
    };
    if let Some(said) = said {
        ui.toast(message.win(), Toast::new(ToastKind::Success, said), tx);
    }
    Outcome::Came
}

/// Shows a version in the form. The editor's undo takes it back.
fn put(letter: &mut Letter, message: Message, id: VersionId) {
    let mut all = letter.versions.all.iter();
    let Some(version) = all.find(|version| version.id == id) else {
        return;
    };
    let (subject, body) = (version.subject.clone(), version.body.clone());
    // Before the text, which would deselect the version it leaves.
    letter.versions.selected = None;
    letter.edit_body(|doc| doc.replace_content(&body));
    // A reply has its conversation's subject.
    if message == Message::New {
        letter.put_subject(&subject);
    }
    let subject = letter.subject.text.clone();
    let body = letter.shown().html.clone();
    // As the editor has it, to be known again.
    if let Some(version) = letter.versions.all.iter_mut().find(|it| it.id == id) {
        version.subject.clone_from(&subject);
        version.body.clone_from(&body);
        version.is_waiting = false;
    }
    letter.versions.selected = Some(Selected { id, subject, body });
}

pub(crate) fn select(ui: &mut Ui, message: Message, id: VersionId, tx: &mut Tx) {
    let letter = letter_mut(ui, message.into());
    let is_ready = letter
        .versions
        .all
        .iter()
        .any(|version| version.id == id && !version.is_loading);
    if letter.work.is_none() && is_ready {
        keep_edited(letter);
        put(letter, message, id);
        super::edited(ui, message, tx);
    }
}

/// Takes a version out of the strip. The one in the form gives way to the last ready one before it, and
/// one that is still to come is not waited for any more.
pub(crate) fn dismiss(ui: &mut Ui, message: Message, id: VersionId, tx: &mut Tx) {
    let letter = letter_mut(ui, message.into());
    if letter.work.is_some() || id == VersionId::Original {
        return;
    }
    let has_original = letter
        .versions
        .all
        .iter()
        .any(|version| version.id == VersionId::Original && !version.is_blank);
    let is_ready = |version: &Version| version.id == id && !version.is_loading;
    if has_original && letter.versions.all.iter().any(is_ready) {
        // Else the original would go with the last version, with the user's edit of that in its place.
        keep_edited(letter);
    }
    let all = &mut letter.versions.all;
    let Some(at) = all.iter().position(|version| version.id == id) else {
        return;
    };
    all.remove(at);
    let before = all[..at]
        .iter()
        .rev()
        .find(|version| !version.is_loading)
        .map(|version| version.id);
    if letter.versions.selected() == Some(id)
        && let Some(before) = before
    {
        put(letter, message, before);
    }
    letter.versions.reset_if_only_original();
    super::edited(ui, message, tx);
}
