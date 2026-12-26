//! The conversation's commands, whoever asks: a button, a key or a menu. A key never does what its
//! button does not offer.

use super::bodies::{self, BodyId, Part};
use super::conversation::Step;
use super::{close, message, pop_out, summary};
use crate::compose::people::headers_of;
use crate::data::label_names::{STARRED, UNREAD, has};
use crate::hotkeys::Command;
use crate::mailbox::actions::{Action, act, confirm_delete_forever};
use crate::mailbox::availability;
use crate::ui::Ui;
use crate::windows::{MAIN, WindowId};
use crate::{labels, reply};
use kisa_contracts::{MailThread, Mailbox, MailboxPlace, MessageId, ReplyAction, ThreadMessage};
use kisa_shared::places::is_listed_in;
use kisa_text::reply_recipients::should_show_reply_all;
use rune::Tx;

/// What the conversation's place allows, with the changes under way laid over it.
#[derive(Clone, Copy)]
pub struct Offer {
    pub archive: bool,
    pub deletes_forever: bool,
    pub is_starred: bool,
    pub is_unread: bool,
    pub move_to_inbox: bool,
    pub not_spam: bool,
    pub report_spam: bool,
    pub star: bool,
}

impl Offer {
    pub fn of(ui: &Ui, thread: &MailThread) -> Self {
        let (labels, places) = ui.data.pending.open_thread(thread);
        let messages = &thread.messages;
        Self {
            archive: availability::can_archive(&places),
            deletes_forever: availability::destructive_action(&places) == Action::DeleteForever,
            is_starred: has(&labels, STARRED),
            is_unread: has(&labels, UNREAD),
            move_to_inbox: availability::has_archived_message(&places, messages),
            not_spam: is_listed_in(&places, &MailboxPlace::System(Mailbox::Spam)),
            report_spam: availability::can_report_spam(&places)
                && availability::has_received_message(messages),
            star: availability::can_star(&places),
        }
    }
}

/// The message that replies and the message shortcuts are about.
pub fn selected(ui: &Ui, win: WindowId) -> Option<&ThreadMessage> {
    let reader = ui.reader(win)?;
    let selected = reader.conversation.selected()?;
    let messages = &reader.thread.as_ref()?.messages;
    messages.iter().find(|message| message.id == *selected)
}

pub fn can_reply_to_all(ui: &Ui, win: WindowId) -> bool {
    ui.reader(win)
        .zip(selected(ui, win))
        .is_some_and(|(reader, message)| {
            should_show_reply_all(reader.key.account_id.as_str(), &headers_of(message))
        })
}

/// The selected message, if it is expanded: copying and the choice of colours are about a body that
/// can be seen.
fn open_body(ui: &Ui, win: WindowId) -> Option<BodyId> {
    let conversation = &ui.reader(win)?.conversation;
    let id = conversation.selected()?;
    conversation
        .is_expanded(id)
        .then(|| BodyId::new(id, Part::Own))
}

pub fn enabled(ui: &Ui, win: WindowId, command: Command) -> bool {
    let Some(reader) = ui.reader(win) else {
        return false;
    };
    // It can be left at any time, even while offline or waiting for mail.
    if command == Command::ThreadClose {
        return true;
    }
    let Some(thread) = &reader.thread else {
        return false;
    };
    let offer = Offer::of(ui, thread);
    match command {
        Command::ThreadNextMessage
        | Command::ThreadPreviousMessage
        | Command::ThreadToggleMessage
        | Command::ThreadToggleAllMessages
        | Command::ThreadReplyToMessage
        | Command::ThreadForwardMessage => !thread.messages.is_empty(),
        Command::ThreadReplyAllToMessage => can_reply_to_all(ui, win),
        Command::ThreadPopout => win == MAIN,
        Command::ThreadToggleThreadStar => offer.star,
        Command::ThreadToggleThreadRead | Command::ThreadTrashThread => true,
        Command::ThreadMarkRead => offer.is_unread,
        Command::ThreadMarkUnread => !offer.is_unread,
        Command::ThreadArchiveThread => offer.archive || offer.move_to_inbox,
        Command::ThreadReportSpam => offer.report_spam,
        Command::ThreadNotSpam => offer.not_spam,
        Command::ThreadCopyMessage => open_body(ui, win).is_some(),
        Command::ThreadToggleMessageColors => open_body(ui, win)
            .and_then(|id| reader.bodies.body(&id))
            .is_some_and(bodies::Body::can_choose_colors),
        Command::ThreadManageLabels => true,
        Command::ThreadCategorize => labels::can_categorize(ui, win),
        Command::ThreadSummarize => summary::next(ui, thread).is_some(),
        // Of the draft that is kept while its form is closed.
        Command::ThreadDiscardDraft => reply::has_draft(ui, win) && !reader.reply.letter.is_busy(),
        _ => false,
    }
}

pub fn run(ui: &mut Ui, win: WindowId, command: Command, tx: &mut Tx) {
    if !enabled(ui, win, command) {
        return;
    }
    match command {
        Command::ThreadClose => close(ui, win, tx),
        Command::ThreadPopout => pop_out(ui, tx),
        Command::ThreadNextMessage => message::step(ui, win, Step::Next, tx),
        Command::ThreadPreviousMessage => message::step(ui, win, Step::Previous, tx),
        Command::ThreadToggleMessage => message::toggle_selected(ui, win, tx),
        Command::ThreadToggleAllMessages => message::toggle_all(ui, win, tx),
        Command::ThreadReplyToMessage => reply(ui, win, ReplyAction::Reply, tx),
        Command::ThreadReplyAllToMessage => reply(ui, win, ReplyAction::ReplyAll, tx),
        Command::ThreadForwardMessage => reply(ui, win, ReplyAction::Forward, tx),
        Command::ThreadCopyMessage => {
            if let Some(id) = open_body(ui, win) {
                bodies::copy(ui, win, &id, tx);
            }
        }
        Command::ThreadToggleMessageColors => {
            if let Some(id) = open_body(ui, win) {
                bodies::toggle_colors(ui, win, &id, tx);
            }
        }
        Command::ThreadManageLabels => {
            if let Some(key) = ui.reader(win).map(|reader| reader.key.clone()) {
                labels::open_picker(ui, win, vec![key], labels::CONVERSATION_PICKER, tx);
            }
        }
        Command::ThreadCategorize => {
            if let Some(key) = ui.reader(win).map(|reader| reader.key.clone()) {
                labels::categorize(ui, win, key);
            }
        }
        Command::ThreadSummarize => summary::run(ui, win),
        Command::ThreadDiscardDraft => reply::discard(ui, win),
        _ => act_on_thread(ui, win, command, tx),
    }
}

pub fn reply(ui: &mut Ui, win: WindowId, action: ReplyAction, tx: &mut Tx) {
    let id: Option<MessageId> = selected(ui, win).map(|message| message.id.clone());
    if let Some(id) = id {
        bodies::release_focus(ui, win);
        reply::start(ui, win, id, action, tx);
    }
}

fn act_on_thread(ui: &mut Ui, win: WindowId, command: Command, tx: &mut Tx) {
    let Some(reader) = ui.reader(win) else {
        return;
    };
    let Some(thread) = &reader.thread else {
        return;
    };
    let offer = Offer::of(ui, thread);
    let key = reader.key.clone();
    let action = match command {
        Command::ThreadToggleThreadStar => Action::SetStarred(!offer.is_starred),
        Command::ThreadToggleThreadRead | Command::ThreadMarkRead | Command::ThreadMarkUnread => {
            Action::SetUnread(!offer.is_unread)
        }
        Command::ThreadArchiveThread if offer.archive => Action::Archive,
        Command::ThreadArchiveThread => Action::MoveToInbox,
        Command::ThreadReportSpam => Action::ReportSpam,
        Command::ThreadNotSpam => Action::NotSpam,
        Command::ThreadTrashThread if offer.deletes_forever => {
            let subject = thread.subject.clone();
            confirm_delete_forever(ui, win, key, &subject);
            return;
        }
        Command::ThreadTrashThread => Action::Trash,
        _ => return,
    };
    act(ui, win, action, key, tx);
}
