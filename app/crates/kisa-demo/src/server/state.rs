//! What a server holds, and how its mail changes. Everything here runs under the server's lock.

use std::collections::{BTreeMap, HashSet};

use kisa_mail::MailError;
use kisa_mail::headers::parse_message_ids;
use kisa_mail::ids::{AccountId, MailboxRole, ModSeq, Uid, UidValidity};
use kisa_mail::session::{ImapMailbox, MailboxState, StoreOperation, WatchOutcome};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use super::hooks::Hooks;
use super::mailbox::{GmailIdentity, INBOX_LABEL, Mailbox, Stored, apply, without_brackets};
use super::{Command, Delivery, Folder, Message, ServerKind};

const DELIMITER: &str = "/";
const INBOX: &str = "INBOX";
const SENT_LABEL: &str = "\\Sent";
const SEEN: &str = "\\Seen";

struct Watcher {
    id: u64,
    path: String,
    report: oneshot::Sender<WatchOutcome>,
}

pub(super) struct State {
    pub(super) account_id: AccountId,
    /// Cancelled, and replaced, when every open connection is dropped.
    pub(super) connections: CancellationToken,
    pub(super) files_sent_mail: bool,
    pub(super) has_condstore: bool,
    pub(super) hooks: Hooks,
    pub(super) kind: ServerKind,
    /// In the order they were made, which is the order they are listed in.
    pub(super) mailboxes: Vec<Mailbox>,
    pub(super) miscounted_unseen: u32,
    modseq: ModSeq,
    /// Gmail numbers messages and conversations from one sequence.
    next_gmail_id: u64,
    next_validity: UidValidity,
    next_watcher: u64,
    /// The commands carried out, once a test asks for them. A demo runs for hours and keeps none.
    pub(super) recorded: Option<Vec<Command>>,
    pub(super) refused_recipients: HashSet<String>,
    pub(super) unlisted: HashSet<String>,
    pub(super) watch_began: Option<oneshot::Sender<()>>,
    watchers: Vec<Watcher>,
}

impl State {
    pub(super) fn new(account_id: AccountId, kind: ServerKind, files_sent_mail: bool) -> Self {
        Self {
            account_id,
            connections: CancellationToken::new(),
            files_sent_mail,
            has_condstore: false,
            hooks: Hooks::default(),
            kind,
            mailboxes: Vec::new(),
            miscounted_unseen: 0,
            modseq: 100,
            next_gmail_id: 1_800_000_000_000_000_000,
            next_validity: 1,
            next_watcher: 0,
            recorded: None,
            refused_recipients: HashSet::new(),
            unlisted: HashSet::new(),
            watch_began: None,
            watchers: Vec::new(),
        }
    }

    // ------------------------------------------------------------ failures

    pub(super) fn missing(&self, path: &str) -> MailError {
        MailError::MailboxMissing {
            account_id: self.account_id.clone(),
            path: path.to_owned(),
        }
    }

    pub(super) fn refused(&self) -> MailError {
        MailError::Protocol {
            account_id: self.account_id.clone(),
            message: "The mail server refused the request".to_owned(),
        }
    }

    // ------------------------------------------------------------ mailboxes

    /// Each mailbox gets a UIDVALIDITY of its own, as on a server, far enough from the next that a
    /// rebuilt mailbox never reaches another's.
    pub(super) fn add_mailbox(&mut self, folder: Folder<'_>) {
        let uid_validity = self.next_validity;
        self.next_validity += 1000;
        let no_select = (!folder.selectable).then_some("\\Noselect");
        self.mailboxes.push(Mailbox {
            highest_modseq: self.modseq,
            info: ImapMailbox {
                delimiter: DELIMITER.to_owned(),
                flags: no_select
                    .into_iter()
                    .chain(folder.special_use)
                    .map(ToOwned::to_owned)
                    .collect(),
                path: folder.path.to_owned(),
                role: MailboxRole::of(folder.path, folder.special_use),
                selectable: folder.selectable,
            },
            messages: BTreeMap::new(),
            uid_next: 1,
            uid_validity,
        });
    }

    pub(super) fn has_mailbox(&self, path: &str) -> bool {
        self.mailboxes
            .iter()
            .any(|mailbox| mailbox.info.path == path)
    }

    pub(super) fn mailbox(&mut self, path: &str) -> Result<&mut Mailbox, MailError> {
        let missing = self.missing(path);

        self.mailboxes
            .iter_mut()
            .find(|mailbox| mailbox.info.path == path)
            .ok_or(missing)
    }

    /// A command that names messages by UID runs only in the mailbox those UIDs were read from:
    /// one made again under the same name numbers its mail afresh.
    pub(super) fn selected(
        &mut self,
        path: &str,
        uid_validity: UidValidity,
    ) -> Result<&mut Mailbox, MailError> {
        let missing = self.missing(path);

        self.mailbox(path)
            .ok()
            .filter(|mailbox| mailbox.uid_validity == uid_validity)
            .ok_or(missing)
    }

    fn path_with_role(&self, role: MailboxRole) -> Option<String> {
        self.mailboxes
            .iter()
            .find(|mailbox| mailbox.info.role == role)
            .map(|mailbox| mailbox.info.path.clone())
    }

    /// Mailboxes under it move with it, keeping UIDVALIDITY.
    pub(super) fn rename_mailbox(&mut self, path: &str, destination: &str) {
        let renamed = |name: &str| match name.strip_prefix(path) {
            Some(rest) if rest.is_empty() || rest.starts_with(DELIMITER) => {
                format!("{destination}{rest}")
            }
            _ => name.to_owned(),
        };

        for mailbox in &mut self.mailboxes {
            mailbox.info.path = renamed(&mailbox.info.path);
        }

        self.relabel(|label| Some(renamed(label)));
    }

    /// A deleted Gmail label comes off its mail, which stays in All Mail.
    pub(super) fn remove_mailbox(&mut self, path: &str) {
        self.mailboxes.retain(|mailbox| mailbox.info.path != path);
        self.relabel(|label| (label != path).then(|| label.to_owned()));
    }

    /// Rewrites labels everywhere, as Gmail does on a rename or a delete: without a new
    /// mod-sequence, so nothing says that the messages changed.
    fn relabel(&mut self, change: impl Fn(&str) -> Option<String>) {
        for mailbox in &mut self.mailboxes {
            for gmail in mailbox
                .messages
                .values_mut()
                .filter_map(|held| held.gmail.as_mut())
            {
                gmail.labels = gmail
                    .labels
                    .iter()
                    .filter_map(|label| change(label))
                    .collect();
            }
        }
    }

    pub(super) fn reset_uid_validity(&mut self, path: &str) -> Result<(), MailError> {
        let mailbox = self.mailbox(path)?;
        mailbox.uid_validity += 1;
        mailbox.uid_next = 1;

        for stored in std::mem::take(&mut mailbox.messages).into_values() {
            self.store(path, stored)?;
        }

        Ok(())
    }

    // ------------------------------------------------------------ mail coming in

    /// A message as it enters a mailbox from outside the server.
    pub(super) fn file(
        &mut self,
        path: &str,
        message: Message,
        delivery: Delivery,
    ) -> Result<Uid, MailError> {
        let gmail = (self.kind == ServerKind::Gmail).then(|| {
            self.next_gmail_id += 1;
            let message_id = delivery
                .gmail_message_id
                .unwrap_or_else(|| self.next_gmail_id.to_string());

            GmailIdentity {
                labels: delivery.gmail_labels,
                thread_id: delivery
                    .gmail_thread_id
                    .or_else(|| self.gmail_thread_of(&message))
                    .unwrap_or_else(|| message_id.clone()),
                message_id,
            }
        });

        self.store(
            path,
            Stored {
                flags: delivery.flags,
                gmail,
                internal_date: delivery.internal_date,
                message,
                modseq: 0,
            },
        )
    }

    /// Takes a message the account sent and keeps a copy where the provider does, if it keeps one:
    /// Gmail in All Mail under a label, others in Sent.
    pub(super) fn accept_sent(&mut self, message: Message, now: i64) {
        let role = match self.kind {
            ServerKind::Folders => MailboxRole::Sent,
            ServerKind::Gmail => MailboxRole::All,
        };

        if self.files_sent_mail
            && let Some(path) = self.path_with_role(role)
        {
            let delivery = Delivery {
                flags: vec![SEEN.to_owned()],
                gmail_labels: vec![SENT_LABEL.to_owned()],
                internal_date: now,
                ..Delivery::default()
            };
            self.file(&path, message, delivery)
                .expect("the mailbox was just found");
        }
    }

    /// The conversation a reply belongs to, from the mail it answers.
    fn gmail_thread_of(&self, message: &Message) -> Option<String> {
        let references = message
            .headers
            .iter()
            .filter(|(name, _)| name.eq_ignore_ascii_case("references"))
            .map(|(_, value)| value.as_str());
        let answered: HashSet<&str> = message
            .envelope
            .in_reply_to
            .as_deref()
            .into_iter()
            .chain(references)
            .flat_map(|value| parse_message_ids(Some(value)))
            .collect();

        self.mailboxes
            .iter()
            .flat_map(|mailbox| mailbox.messages.values())
            .find(|held| without_brackets(&held.message).is_some_and(|id| answered.contains(id)))
            .and_then(|held| Some(held.gmail.as_ref()?.thread_id.clone()))
    }

    fn store(&mut self, path: &str, mut stored: Stored) -> Result<Uid, MailError> {
        let is_in_inbox = stored.is_in_gmail_inbox();
        self.modseq += 1;
        stored.modseq = self.modseq;
        let modseq = self.modseq;
        let mailbox = self.mailbox(path)?;
        let uid = mailbox.uid_next;
        mailbox.uid_next += 1;
        mailbox.highest_modseq = modseq;
        mailbox.messages.insert(uid, stored);
        self.report(path, WatchOutcome::Arrived);

        if is_in_inbox && self.holds_gmail_inbox(path) {
            self.report(INBOX, WatchOutcome::Arrived);
        }

        Ok(uid)
    }

    /// Copies into `destination`, which a server refuses when it is gone. Gmail's Inbox is a
    /// label: mail moved there is filed in All Mail.
    pub(super) fn copy(
        &mut self,
        path: &str,
        uid_validity: UidValidity,
        uids: &[Uid],
        destination: &str,
        removes_originals: bool,
    ) -> Result<(), MailError> {
        let to_gmail_inbox =
            self.kind == ServerKind::Gmail && destination.eq_ignore_ascii_case(INBOX);
        let target = if to_gmail_inbox {
            self.path_with_role(MailboxRole::All)
        } else {
            Some(destination.to_owned())
        };
        let Some(target) = target.filter(|target| self.has_mailbox(target)) else {
            return Err(self.refused());
        };

        for uid in uids {
            let Some(stored) = self.selected(path, uid_validity)?.messages.get(uid) else {
                continue;
            };
            let mut stored = stored.clone();

            if to_gmail_inbox && let Some(gmail) = &mut stored.gmail {
                apply(
                    &mut gmail.labels,
                    StoreOperation::Add,
                    &[INBOX_LABEL.to_owned()],
                );
            }

            self.store(&target, stored)?;

            if removes_originals {
                self.remove(path, &[*uid])?;
            }
        }

        // Also for no messages at all: the mailbox they were named in has to be there.
        self.selected(path, uid_validity).map(|_| ())
    }

    // ------------------------------------------------------------ mail changing

    pub(super) fn remove(&mut self, path: &str, uids: &[Uid]) -> Result<(), MailError> {
        let messages = &mut self.mailbox(path)?.messages;
        let removed: Vec<Stored> = uids.iter().filter_map(|uid| messages.remove(uid)).collect();

        if !removed.is_empty() {
            self.report(path, WatchOutcome::Changed);
        }

        if self.holds_gmail_inbox(path) && removed.iter().any(Stored::is_in_gmail_inbox) {
            self.report(INBOX, WatchOutcome::Changed);
        }

        Ok(())
    }

    /// Changes one message's flags, and tells the clients waiting there.
    pub(super) fn change_flags(
        &mut self,
        path: &str,
        uid: Uid,
        change: impl FnOnce(&mut Vec<String>),
    ) -> Result<(), MailError> {
        let modseq = self.modseq + 1;
        let mailbox = self.mailbox(path)?;
        let Some(stored) = mailbox.messages.get_mut(&uid) else {
            return Ok(());
        };
        change(&mut stored.flags);
        stored.modseq = modseq;
        let is_in_inbox = stored.is_in_gmail_inbox();
        mailbox.highest_modseq = modseq;
        self.modseq = modseq;
        self.report(path, WatchOutcome::Changed);

        if is_in_inbox && self.holds_gmail_inbox(path) {
            self.report(INBOX, WatchOutcome::Changed);
        }

        Ok(())
    }

    /// Changes one message's Gmail labels. Gmail reports that in no mailbox but the Inbox, where
    /// mail comes and goes with its label.
    pub(super) fn change_labels(
        &mut self,
        path: &str,
        uid: Uid,
        change: impl FnOnce(&mut Vec<String>),
    ) -> Result<(), MailError> {
        let modseq = self.modseq + 1;
        let mailbox = self.mailbox(path)?;
        let Some(stored) = mailbox.messages.get_mut(&uid) else {
            return Ok(());
        };
        let was_in_inbox = stored.is_in_gmail_inbox();
        let Some(gmail) = &mut stored.gmail else {
            return Ok(());
        };
        change(&mut gmail.labels);
        stored.modseq = modseq;
        let is_in_inbox = stored.is_in_gmail_inbox();
        mailbox.highest_modseq = modseq;
        self.modseq = modseq;

        if was_in_inbox != is_in_inbox && self.holds_gmail_inbox(path) {
            let outcome = if is_in_inbox {
                WatchOutcome::Arrived
            } else {
                WatchOutcome::Changed
            };
            self.report(INBOX, outcome);
        }

        Ok(())
    }

    // ------------------------------------------------------------ waiting clients

    /// Gmail's Inbox shows the mail in All Mail that has its label. The mail itself is kept in All
    /// Mail, so what happens there is news for clients waiting in the Inbox too.
    fn holds_gmail_inbox(&self, path: &str) -> bool {
        self.kind == ServerKind::Gmail
            && self.path_with_role(MailboxRole::All).as_deref() == Some(path)
    }

    pub(super) fn add_watcher(&mut self, path: &str) -> (u64, oneshot::Receiver<WatchOutcome>) {
        let (report, reported) = oneshot::channel();
        self.next_watcher += 1;
        self.watchers.push(Watcher {
            id: self.next_watcher,
            path: path.to_owned(),
            report,
        });

        if let Some(began) = self.watch_began.take() {
            // Fails only when nobody waits for it any more.
            let _ = began.send(());
        }

        (self.next_watcher, reported)
    }

    pub(super) fn remove_watcher(&mut self, id: u64) {
        self.watchers.retain(|watcher| watcher.id != id);
    }

    pub(super) fn report(&mut self, path: &str, outcome: WatchOutcome) {
        for watcher in self.watchers.extract_if(.., |watcher| watcher.path == path) {
            // Fails only for a wait that was abandoned meanwhile.
            let _ = watcher.report.send(outcome);
        }
    }

    pub(super) fn end_watches(&mut self) {
        for watcher in self.watchers.drain(..) {
            let _ = watcher.report.send(WatchOutcome::Quiet);
        }
    }

    // ------------------------------------------------------------ answers

    pub(super) fn status(&mut self, path: &str) -> Result<MailboxState, MailError> {
        let (has_condstore, miscounted) = (self.has_condstore, self.miscounted_unseen);
        let mailbox = self.mailbox(path)?;
        let is_unseen = |held: &&Stored| !held.flags.iter().any(|flag| flag == SEEN);
        let unseen = mailbox.messages.values().filter(is_unseen).count();

        Ok(MailboxState {
            highest_modseq: has_condstore.then_some(mailbox.highest_modseq),
            messages: count(mailbox.messages.len()),
            path: path.to_owned(),
            uid_next: mailbox.uid_next,
            uid_validity: mailbox.uid_validity,
            unseen: Some(count(unseen) + miscounted),
        })
    }

    pub(super) fn record(&mut self, command: &Command) {
        if let Some(recorded) = &mut self.recorded {
            recorded.push(command.clone());
        }
    }
}

fn count(items: usize) -> u32 {
    u32::try_from(items).unwrap_or(u32::MAX)
}
