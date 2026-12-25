//! What is being written: the fields of a new email or of a reply, and what makes a draft of them.
//!
//! Every form with these fields holds a [`Letter`], the template editor's too. A [`Place`] says which.
//! Only a [`Message`] can become a draft or be sent: a template has no way there.

use super::create::Create;
use super::files::Files;
use super::link::LinkEditor;
use super::people::Recipients;
use super::signature::SignatureView;
use super::versions::Versions;
use crate::templates::SlashMenu;
use crate::ui::Ui;
use crate::windows::{MAIN, WindowId};
use kisa_composer::{ComposerDoc, ComposerValue};
use kisa_contracts::{
    AccountId, DraftId, DraftInput, DraftKind, EmailSignature, HtmlAndText, MessageId,
    SignatureSnapshot, ThreadId,
};
use kisa_kit::collapse::Widths;
use kisa_kit::scroll_fade::EdgeFades;
use kisa_kit::ui::input::put_text;
use kisa_shared::signature::{should_include_signature, signature_snapshot};
use kisa_shared::subject::truncate_subject;
use kisa_text::whitespace::trim;
use rune::TextEdit;
use std::borrow::Cow;
use std::sync::atomic::{AtomicU64, Ordering};
use uuid::Uuid;

/// Where a letter is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Place {
    /// The New email page, or a scheduled email in it.
    New,
    /// The reply area of the conversation in this window.
    Reply(WindowId),
    /// The form of the Templates page.
    Template,
}

/// A place whose letter is mail. Everything that saves, attaches or sends takes this and not a
/// [`Place`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Message {
    New,
    Reply(WindowId),
}

impl From<Message> for Place {
    fn from(message: Message) -> Self {
        match message {
            Message::New => Self::New,
            Message::Reply(win) => Self::Reply(win),
        }
    }
}

impl Message {
    pub fn win(self) -> WindowId {
        Place::from(self).win()
    }
}

impl Place {
    pub fn win(self) -> WindowId {
        match self {
            Self::New | Self::Template => MAIN,
            Self::Reply(win) => win,
        }
    }

    /// The key of one of its elements.
    pub fn key(self, part: &str) -> String {
        match self {
            Self::New => format!("compose-{part}"),
            Self::Reply(_) => format!("reply-{part}"),
            Self::Template => format!("template-{part}"),
        }
    }

    pub fn body_key(self) -> &'static str {
        match self {
            Self::New => "compose-body",
            Self::Reply(_) => "reply-body",
            Self::Template => "template-body",
        }
    }
}

/// What the form is doing that must end before anything else may start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Work {
    Sending,
    Scheduling,
    /// Saving what was written, to go once it is safe.
    Leaving,
}

/// The engine keeps a draft with the letter's id, under this account. Saving moves it to the sender of
/// then, but discarding has to name the account it is under.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Stored {
    pub account_id: Option<AccountId>,
}

pub(crate) struct Letter {
    pub id: DraftId,
    pub stored: Option<Stored>,
    /// Another number for every content put into the form, also for the same draft opened twice. An
    /// answer counts only while the letter it was asked for still has it.
    stamp: u64,
    kind: DraftKind,
    message_id: Option<MessageId>,
    thread_id: Option<ThreadId>,
    /// The sender as chosen. It may be disconnected by now; see [`sender`].
    pub account_id: Option<AccountId>,
    pub to: Recipients,
    pub cc: Recipients,
    pub bcc: Recipients,
    pub subject: TextEdit,
    pub body: ComposerDoc,
    /// The body as it is shown, for what the view asks in every frame.
    shown: ComposerValue,
    pub files: Files,
    pub signature: Option<SignatureSnapshot>,
    pub signature_removed: bool,
    pub versions: Versions,
    pub create: Create,
    pub link: LinkEditor,
    pub slash: SlashMenu,
    pub signature_view: SignatureView,
    /// Of the addresses in the From row.
    pub name_widths: Widths,
    pub history_fades: EdgeFades,
    /// Files are held over the form.
    pub is_dropped_on: bool,
    pub work: Option<Work>,
}

impl Default for Letter {
    fn default() -> Self {
        Self::blank(None, &EmailSignature::default())
    }
}

fn next_stamp() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    LAST.fetch_add(1, Ordering::Relaxed) + 1
}

pub(crate) fn new_draft_id() -> DraftId {
    DraftId::new(Uuid::new_v4().to_string()).unwrap_or_else(|_| unreachable!("not empty"))
}

impl Letter {
    /// An empty new email.
    pub fn blank(account_id: Option<AccountId>, signature: &EmailSignature) -> Self {
        let signature = account_id
            .as_ref()
            .and_then(|account_id| signature_for(account_id, signature, DraftKind::New));
        Self::of(DraftInput {
            account_id,
            attachments: Vec::new(),
            bcc: Vec::new(),
            body: HtmlAndText::default(),
            cc: Vec::new(),
            id: new_draft_id(),
            kind: DraftKind::New,
            message_id: None,
            signature,
            signature_removed: false,
            subject: String::new(),
            thread_id: None,
            to: Vec::new(),
        })
    }

    pub fn of(draft: DraftInput) -> Self {
        let body = ComposerDoc::new(&draft.body.html);
        Self {
            shown: body.value(),
            id: draft.id,
            stored: None,
            stamp: next_stamp(),
            kind: draft.kind,
            message_id: draft.message_id,
            thread_id: draft.thread_id,
            account_id: draft.account_id,
            to: Recipients::of(draft.to),
            cc: Recipients::of(draft.cc),
            bcc: Recipients::of(draft.bcc),
            subject: TextEdit::new(draft.subject),
            body,
            files: Files::of(draft.attachments),
            signature: draft.signature,
            signature_removed: draft.signature_removed,
            versions: Versions::default(),
            create: Create::default(),
            link: LinkEditor::default(),
            slash: SlashMenu::default(),
            signature_view: SignatureView::default(),
            name_widths: Widths::default(),
            history_fades: EdgeFades::default(),
            is_dropped_on: false,
            work: None,
        }
    }

    /// A draft that the engine has, to go on with.
    pub fn stored(draft: DraftInput) -> Self {
        let stored = Stored {
            account_id: draft.account_id.clone(),
        };
        Self {
            stored: Some(stored),
            ..Self::of(draft)
        }
    }

    pub fn stamp(&self) -> u64 {
        self.stamp
    }

    /// The message that is answered or forwarded.
    pub fn message_id(&self) -> Option<&MessageId> {
        self.message_id.as_ref()
    }

    pub fn kind(&self) -> DraftKind {
        self.kind
    }

    /// The draft it is now. `sender` is the account if it is still connected. Private, so that
    /// [`draft`] is the only way to one.
    fn to_draft(&self, sender: Option<&AccountId>) -> DraftInput {
        let ComposerValue { html, text, .. } = self.body.value();
        DraftInput {
            account_id: sender.cloned(),
            attachments: self.files.sent_with(&self.body),
            bcc: self.bcc.addresses.clone(),
            body: HtmlAndText { html, text },
            cc: self.cc.addresses.clone(),
            id: self.id.clone(),
            kind: self.kind,
            message_id: self.message_id.clone(),
            // A signature of an account that is gone would be refused, and the text with it.
            signature: self
                .signature
                .clone()
                .filter(|signature| Some(&signature.account_id) == sender),
            signature_removed: self.signature_removed,
            subject: self.subject.text.clone(),
            thread_id: self.thread_id.clone(),
            to: self.to.addresses.clone(),
        }
    }

    pub fn shown(&self) -> &ComposerValue {
        &self.shown
    }

    /// Nothing worth keeping is in the form.
    pub fn is_empty(&self) -> bool {
        self.files.sent_with(&self.body).is_empty()
            && [&self.to, &self.cc, &self.bcc]
                .iter()
                .all(|field| field.addresses.is_empty())
            && self.has_blank_subject()
            && trim(&self.shown.text).is_empty()
    }

    pub fn has_blank_subject(&self) -> bool {
        trim(&self.subject.text).is_empty()
    }

    /// AI at work, reading a file, or the form's own work.
    pub fn is_busy(&self) -> bool {
        self.work.is_some() || self.versions.is_running() || self.files.is_reading()
    }

    /// The fields take no input: what they hold is on its way.
    pub fn is_locked(&self) -> bool {
        matches!(self.work, Some(Work::Sending | Work::Scheduling))
    }

    pub fn recipients(&self) -> [&Recipients; 3] {
        [&self.to, &self.cc, &self.bcc]
    }

    pub fn has_invalid_recipient(&self) -> bool {
        self.recipients().iter().any(|field| field.is_invalid)
    }

    /// Changes the body other than by typing. The editor's undo takes it back.
    pub fn edit_body<T>(&mut self, change: impl FnOnce(&mut ComposerDoc) -> T) -> T {
        let done = change(&mut self.body);
        self.body_changed();
        done
    }

    /// The editor changed the body.
    pub fn body_changed(&mut self) {
        let value = self.body.value();
        if value == self.shown {
            return;
        }
        self.shown = value;
        self.versions.edited(&self.subject.text, &self.shown.html);
    }

    /// Those of the same text, read anew.
    pub fn put_versions(&mut self, versions: Versions) {
        self.versions = versions;
        self.versions.edited(&self.subject.text, &self.shown.html);
    }

    /// Another text, with no way back to the one before.
    pub fn put_body(&mut self, html: &str) {
        self.body = ComposerDoc::new(html);
        self.body_changed();
    }

    pub fn put_subject(&mut self, subject: &str) {
        put_text(&mut self.subject, truncate_subject(Cow::Borrowed(subject)));
    }

    /// The user typed in the subject.
    pub fn subject_changed(&mut self) {
        if let Cow::Owned(cut) = truncate_subject(Cow::Borrowed(&self.subject.text)) {
            put_text(&mut self.subject, cut);
        }
        self.versions.edited(&self.subject.text, &self.shown.html);
    }
}

/// What the account's settings put under a message of this kind.
pub(crate) fn signature_for(
    account_id: &AccountId,
    signature: &EmailSignature,
    kind: DraftKind,
) -> Option<SignatureSnapshot> {
    if should_include_signature(signature, kind) {
        signature_snapshot(account_id, signature)
    } else {
        None
    }
}

pub(crate) fn letter(ui: &Ui, place: Place) -> Option<&Letter> {
    match place {
        Place::New => Some(&ui.main().compose.letter),
        Place::Reply(win) => ui.reader(win).map(|reader| &reader.reply.letter),
        Place::Template => Some(&ui.main().templates.letter),
    }
}

/// The letter to change. Once a conversation has closed this is one that nobody sees.
pub(crate) fn letter_mut(ui: &mut Ui, place: Place) -> &mut Letter {
    match place {
        Place::New => &mut ui.main_mut().compose.letter,
        Place::Reply(win) => &mut ui.reader_mut(win).reply.letter,
        Place::Template => &mut ui.main_mut().templates.letter,
    }
}

/// The letter if it is still the one that something was asked for.
pub(crate) fn letter_for(ui: &mut Ui, place: Place, stamp: u64) -> Option<&mut Letter> {
    Some(letter_mut(ui, place)).filter(|letter| letter.stamp == stamp)
}

/// The account it is sent from: the chosen one while it is connected.
pub(crate) fn sender(ui: &Ui, place: Place) -> Option<&AccountId> {
    letter(ui, place)?
        .account_id
        .as_ref()
        .filter(|account_id| ui.data.accounts.contains(account_id))
}

pub(crate) fn draft(ui: &Ui, message: Message) -> Option<DraftInput> {
    let place = message.into();
    let letter = letter(ui, place)?;
    // A conversation without a reply has a blank letter, which is no draft of it.
    let is_new = letter.kind == DraftKind::New;
    (is_new == (message == Message::New)).then(|| letter.to_draft(sender(ui, place)))
}
