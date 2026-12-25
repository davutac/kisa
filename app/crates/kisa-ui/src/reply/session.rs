//! The draft of a conversation while its window shows it: when it is read, written and dropped.
//!
//! It is written only for what the user changed here. Opening it, or closing it unchanged, writes
//! nothing, so a window with an older copy cannot put that back over a newer one. When the draft goes,
//! because this window or another sent or discarded it, nothing may write it back.

use crate::compose::create::Create;
use crate::compose::drafts;
use crate::compose::files;
use crate::compose::letter::{
    Letter, Message, Place, Stored, Work, draft, letter_for, new_draft_id, signature_for,
};
use crate::compose::people::{self, headers_of};
use crate::ui::Ui;
use crate::windows::WindowId;
use kisa_contracts::{
    Draft, DraftChange, DraftDiscard, DraftInput, DraftKind, HtmlAndText, MessageId, ReplyAction,
};
use kisa_text::reply_recipients::{MessageAction, initial_reply_recipients};
use kisa_text::whitespace::trim;
use rune::Tx;
use std::time::Duration;

/// How long typing must rest before the draft is saved.
const REST: Duration = Duration::from_millis(450);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Load {
    #[default]
    NotAsked,
    Loading,
    Failed,
    Loaded,
}

/// What this window knows of the stored draft.
#[derive(Default)]
pub(crate) struct Copy {
    /// What it last stored, or started from.
    stored: Option<DraftInput>,
    /// Saves asked for whose announcement has not come back yet, oldest first.
    own_saves: Vec<DraftInput>,
    /// Another window has written it since.
    is_written_elsewhere: bool,
    /// Saves without an answer yet.
    under_way: usize,
    /// It is being discarded here, so nothing may write it back.
    is_ending: bool,
    changes: u64,
}

/// What a draft says, the same in every window: each has its own references to the files.
fn says_the_same(one: &DraftInput, other: &DraftInput) -> bool {
    let files = |draft: &DraftInput| {
        let files = draft.attachments.iter();
        files
            .map(|file| (file.id.clone(), file.content_id.clone()))
            .collect::<Vec<_>>()
    };
    one.body == other.body
        && one.subject == other.subject
        && one.to == other.to
        && one.cc == other.cc
        && one.bcc == other.bcc
        && one.signature == other.signature
        && files(one) == files(other)
}

/// Whether the conversation has a draft here, open or closed.
pub(crate) fn has_draft(ui: &Ui, win: WindowId) -> bool {
    ui.reader(win)
        .is_some_and(|reader| reader.reply.letter.kind() != DraftKind::New)
}

/// Reads the draft that the conversation may have, and opens it.
pub(crate) fn load(ui: &mut Ui, win: WindowId) {
    let Some(reader) = ui.reader(win) else {
        return;
    };
    if matches!(reader.reply.load, Load::Loading | Load::Loaded) {
        return;
    }
    let key = reader.key().clone();
    let kept = ui.reply_notes.closed.remove(&key);
    let state = &mut ui.reader_mut(win).reply;
    state.load = Load::Loading;
    if let Some(kept) = kept {
        state.letter.create = Create::restored(kept);
    }
    let asked = key.clone();
    drafts::load_for_thread(ui, win, key, move |ui, reply, tx| {
        let is_here = ui
            .reader(win)
            .is_some_and(|reader| *reader.key() == asked && reader.reply.load == Load::Loading);
        if !is_here {
            return;
        }
        let state = &mut ui.reader_mut(win).reply;
        let wanted = state.wanted.take();
        match reply {
            Err(error) => {
                state.load = Load::Failed;
                ui.show_error(win, error.message(), tx);
                return;
            }
            Ok(found) => {
                state.load = Load::Loaded;
                // One that was announced meanwhile is as new.
                if let Some(found) = found
                    && !has_draft(ui, win)
                {
                    adopt(ui, win, found);
                }
                if has_draft(ui, win) {
                    ui.reader_mut(win).reply.is_open = true;
                }
            }
        }
        if let Some((message_id, action)) = wanted {
            super::start(ui, win, message_id, action, tx);
        }
    });
}

/// Shows a stored draft in the area.
fn adopt(ui: &mut Ui, win: WindowId, found: Draft) {
    let state = &mut ui.reader_mut(win).reply;
    // What the user asks AI for is of this window, and no part of the draft.
    let create = std::mem::take(&mut state.letter.create);
    state.letter = Letter::stored(found.input);
    state.letter.create = create;
    state.copy = Copy::default();
    // As the editor reads it, so that only an edit counts as a change.
    let stored = draft(ui, Message::Reply(win));
    ui.reader_mut(win).reply.copy.stored = stored;
    files::load_previews(ui, Message::Reply(win));
}

/// The conversation closes: keeps its notes for AI until it opens again.
pub(crate) fn keep_notes(ui: &mut Ui, win: WindowId) {
    let Some(reader) = ui.reader(win) else {
        return;
    };
    let letter = &reader.reply.letter;
    // Those of a reply that is being sent or discarded go with it.
    if letter.work == Some(Work::Sending) || reader.reply.copy.is_ending {
        return;
    }
    let key = reader.key().clone();
    if !ui.data.accounts.contains(&key.account_id) {
        return;
    }
    if let Some(kept) = letter.create.keep() {
        ui.reply_notes.closed.insert(key, kept);
    }
}

/// Forgets the draft with its notes for AI: it was sent, discarded, or removed by another window.
pub(crate) fn clear(ui: &mut Ui, win: WindowId, tx: &mut Tx) {
    // Another window may have closed with notes for the same reply.
    if let Some(key) = ui.reader(win).map(|reader| reader.key().clone()) {
        ui.reply_notes.closed.remove(&key);
    }
    clear_draft(ui, win, tx);
    ui.reader_mut(win).reply.letter.create = Create::default();
}

/// The notes stay for the next reply to the conversation.
fn clear_draft(ui: &mut Ui, win: WindowId, tx: &mut Tx) {
    // Left to itself, Rune would pass the keyboard to a neighbour, with a ring around it.
    if tx.focused().is_some_and(|key| key.starts_with("reply-")) {
        tx.blur();
    }
    let state = &mut ui.reader_mut(win).reply;
    let create = std::mem::take(&mut state.letter.create);
    state.letter = Letter::default();
    state.letter.create = create;
    state.copy = Copy::default();
    state.is_open = false;
}

struct FirstRecipients {
    to: Vec<String>,
    cc: Vec<String>,
}

/// Whom an answer to a message goes to at first.
fn first_recipients(
    ui: &Ui,
    win: WindowId,
    message_id: &MessageId,
    action: ReplyAction,
) -> Option<FirstRecipients> {
    let thread = ui.reader(win)?.thread()?;
    let message = thread
        .messages
        .iter()
        .find(|message| message.id == *message_id)?;
    let action = match action {
        ReplyAction::Forward => MessageAction::Forward,
        ReplyAction::Reply => MessageAction::Reply,
        ReplyAction::ReplyAll => MessageAction::ReplyAll,
    };
    let account = thread.account_id.as_str();
    let headers = headers_of(message);
    let recipients = initial_reply_recipients(account, action, &headers);
    let owned = |all: Vec<&str>| all.into_iter().map(str::to_owned).collect();
    Some(FirstRecipients {
        to: owned(recipients.to),
        cc: owned(recipients.cc),
    })
}

/// The conversation has no draft yet: starts one and saves it at once, which claims the
/// conversation's only place for one.
pub(crate) fn create(
    ui: &mut Ui,
    win: WindowId,
    message_id: MessageId,
    action: ReplyAction,
    tx: &mut Tx,
) {
    let Some(recipients) = first_recipients(ui, win, &message_id, action) else {
        return;
    };
    let Some(key) = ui.reader(win).map(|reader| reader.key().clone()) else {
        return;
    };
    let kind = DraftKind::from(action);
    let settings = ui.data.account_settings.of(&key.account_id);
    let input = DraftInput {
        signature: signature_for(&key.account_id, &settings.email_signature, kind),
        account_id: Some(key.account_id),
        attachments: Vec::new(),
        bcc: Vec::new(),
        body: HtmlAndText::default(),
        cc: recipients.cc,
        id: new_draft_id(),
        kind,
        message_id: Some(message_id),
        signature_removed: false,
        subject: String::new(),
        thread_id: Some(key.thread_id),
        to: recipients.to,
    };
    let state = &mut ui.reader_mut(win).reply;
    let create = std::mem::take(&mut state.letter.create);
    state.letter = Letter::of(input);
    state.letter.create = create;
    state.copy = Copy::default();
    state.is_open = true;
    tx.focus(Place::Reply(win).body_key(), true);
    save(ui, win, tx, |_, _, _| {});
}

/// Something in the form changed: saves it once the user rests.
pub(crate) fn changed(ui: &mut Ui, win: WindowId) {
    if !has_draft(ui, win) {
        return;
    }
    let state = &mut ui.reader_mut(win).reply;
    state.copy.changes += 1;
    let (change, stamp) = (state.copy.changes, state.letter.stamp());
    ui.after(win, REST, move |ui, tx| {
        let is_last = letter_for(ui, Place::Reply(win), stamp).is_some()
            && ui.reader_mut(win).reply.copy.changes == change
            // Sending saves what it sends.
            && ui.reader_mut(win).reply.letter.work != Some(Work::Sending);
        if is_last {
            save(ui, win, tx, |_, _, _| {});
        }
    });
}

/// Saves what the form holds if it says something new, and answers whether it is stored.
pub(crate) fn save(
    ui: &mut Ui,
    win: WindowId,
    tx: &mut Tx,
    then: impl FnOnce(&mut Ui, bool, &mut Tx) + Send + 'static,
) {
    let input = draft(ui, Message::Reply(win));
    let copy = &mut ui.reader_mut(win).reply.copy;
    let Some(input) = input.filter(|_| !copy.is_ending) else {
        return then(ui, false, tx);
    };
    // While a save is under way, what is stored is about to be something else.
    let is_known = copy.under_way == 0
        && copy
            .stored
            .as_ref()
            .is_some_and(|stored| says_the_same(stored, &input));
    if is_known {
        return then(ui, true, tx);
    }
    copy.own_saves.push(input.clone());
    copy.under_way += 1;
    let letter = &mut ui.reader_mut(win).reply.letter;
    letter.stored = Some(Stored {
        account_id: input.account_id.clone(),
    });
    let stamp = letter.stamp();
    let sent = input.clone();
    drafts::save(ui, win, input, move |ui, reply, tx| {
        let is_saved = reply.is_ok();
        if letter_for(ui, Place::Reply(win), stamp).is_some() {
            let copy = &mut ui.reader_mut(win).reply.copy;
            copy.under_way -= 1;
            if is_saved {
                copy.stored = Some(sent);
                copy.is_written_elsewhere = false;
            } else {
                copy.own_saves.retain(|own| !says_the_same(own, &sent));
            }
        }
        if let Err(error) = reply {
            ui.show_error(win, error.message(), tx);
        }
        then(ui, is_saved, tx);
    });
}

/// Nothing was written: no text, no files, and the recipients are the first ones.
fn is_untouched(ui: &Ui, win: WindowId) -> bool {
    let Some(draft) = draft(ui, Message::Reply(win)) else {
        return true;
    };
    let action = match draft.kind {
        DraftKind::Forward => ReplyAction::Forward,
        DraftKind::ReplyAll => ReplyAction::ReplyAll,
        DraftKind::New | DraftKind::Reply => ReplyAction::Reply,
    };
    let first = draft
        .message_id
        .as_ref()
        .and_then(|message_id| first_recipients(ui, win, message_id, action));
    let has_first_recipients = first
        .is_some_and(|first| draft.to == first.to && draft.cc == first.cc && draft.bcc.is_empty());
    has_first_recipients
        && draft.attachments.is_empty()
        && trim(&draft.subject).is_empty()
        && trim(&draft.body.text).is_empty()
}

/// The area closes, or the conversation with it: keeps what was written, or drops a draft in which
/// nothing was.
pub(crate) fn settle(ui: &mut Ui, win: WindowId, tx: &mut Tx) {
    if !has_draft(ui, win) {
        return;
    }
    let is_complete = people::commit_all(ui, Place::Reply(win), false, tx);
    if !(is_complete && is_untouched(ui, win)) {
        save(ui, win, tx, |_, _, _| {});
        return;
    }
    let state = &mut ui.reader_mut(win).reply;
    // Untouched here, but another window's copy may not be.
    if state.copy.is_written_elsewhere || state.copy.is_ending {
        return;
    }
    if let Some(Stored { account_id }) = state.letter.stored.take() {
        // A later save must not take it for stored.
        state.copy.stored = None;
        let request = DraftDiscard {
            account_id,
            draft_id: state.letter.id.clone(),
            preserve_attachments: false,
        };
        let id = request.draft_id.clone();
        ui.reply_notes.tidied.insert(id.clone());
        drafts::discard(ui, win, request, move |ui, reply, tx| {
            if let Err(error) = reply {
                ui.reply_notes.tidied.remove(&id);
                ui.show_error(win, error.message(), tx);
            }
        });
    }
}

/// Deletes the draft, which the user has agreed to. If that fails it is still here.
pub(crate) fn discard(ui: &mut Ui, win: WindowId) {
    let state = &mut ui.reader_mut(win).reply;
    if state.letter.is_busy() || state.copy.is_ending {
        return;
    }
    state.copy.is_ending = true;
    let stamp = state.letter.stamp();
    let request = DraftDiscard {
        account_id: state.letter.account_id.clone(),
        draft_id: state.letter.id.clone(),
        preserve_attachments: false,
    };
    drafts::discard(ui, win, request, move |ui, reply, tx| {
        let is_here = letter_for(ui, Place::Reply(win), stamp).is_some();
        match reply {
            Ok(()) if is_here => clear(ui, win, tx),
            Ok(()) => {}
            Err(error) => {
                if is_here {
                    ui.reader_mut(win).reply.copy.is_ending = false;
                }
                ui.show_error(win, error.message(), tx);
            }
        }
    });
}

/// A draft changed, here or in another window.
pub(crate) fn heard(ui: &mut Ui, win: WindowId, change: &DraftChange, tx: &mut Tx) {
    let Some(key) = ui.reader(win).map(|reader| reader.key().clone()) else {
        return;
    };
    match change {
        DraftChange::Remove {
            account_id,
            draft_id,
            ..
        } => {
            let is_ours = account_id.as_ref() == Some(&key.account_id)
                && has_draft(ui, win)
                && ui.reader_mut(win).reply.letter.id == *draft_id;
            if !is_ours {
                return;
            }
            let is_tidied = ui.reply_notes.tidied.contains(draft_id);
            let state = &ui.reader_mut(win).reply;
            let is_over = state.copy.is_ending || state.letter.work == Some(Work::Sending);
            if is_tidied && !is_over {
                clear_draft(ui, win, tx);
            } else {
                clear(ui, win, tx);
            }
        }
        DraftChange::Upsert(saved) => {
            let is_ours = saved.input.account_id.as_ref() == Some(&key.account_id)
                && saved.input.thread_id.as_ref() == Some(&key.thread_id);
            if is_ours {
                heard_saved(ui, win, saved);
                let is_expected = super::is_draft_expected(ui, &saved.input.id)
                    && ui.reader_mut(win).reply.letter.id == saved.input.id;
                if is_expected {
                    ui.reader_mut(win).reply.is_open = true;
                    tx.focus(Place::Reply(win).body_key(), true);
                }
            }
        }
    }
}

fn heard_saved(ui: &mut Ui, win: WindowId, saved: &Draft) {
    if !has_draft(ui, win) {
        adopt(ui, win, saved.clone());
        return;
    }
    let shown = draft(ui, Message::Reply(win));
    let state = &mut ui.reader_mut(win).reply;
    if state.letter.id != saved.input.id {
        return;
    }
    let copy = &mut state.copy;
    let is_same = |own: &DraftInput| says_the_same(own, &saved.input);
    if let Some(at) = copy.own_saves.iter().position(is_same) {
        // They come in order, so the ones before it are not coming any more.
        copy.own_saves.drain(..=at);
        return;
    }
    if copy.stored.as_ref().is_some_and(is_same) {
        return;
    }
    // Another window wrote it. What was changed here stays, and a copy that was not follows.
    let is_edited = copy.under_way > 0
        || shown
            .zip(copy.stored.as_ref())
            .is_none_or(|(shown, stored)| !says_the_same(&shown, stored));
    if is_edited || state.letter.is_busy() {
        copy.is_written_elsewhere = true;
    } else {
        adopt(ui, win, saved.clone());
    }
}
