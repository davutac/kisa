//! Kisa's connection to the fake server.

use std::collections::HashSet;
use std::sync::{Arc, PoisonError};

use kisa_mail::ids::{ModSeq, Uid, UidValidity};
use kisa_mail::session::{
    FetchFields, FetchedMessage, ImapMailbox, ImapSession, MailboxSearch, MailboxState,
    StoreOperation, UidSelection, WatchOptions, WatchOutcome,
};
use kisa_mail::{Fut, MailError};
use tokio::sync::oneshot;

use super::{FakeImapServer, FakeMailbox, FetchCall, State, StatusFailure, Watcher, to_fetched};
use crate::support::harness::account_id;

pub struct FakeSession {
    server: FakeImapServer,
}

/// Calls a hook with the server unlocked, so it can change the server.
macro_rules! call_hook {
    ($server:expr, $hook:ident, $($argument:expr),*) => {{
        let hook = $server.lock().hooks.$hook.clone();
        hook.map(|hook| {
            let mut hook = hook.lock().unwrap_or_else(PoisonError::into_inner);
            hook($($argument),*)
        })
    }};
}

impl FakeSession {
    pub(super) fn new(server: FakeImapServer) -> Self {
        Self { server }
    }

    /// `on_read`, for a read of a mailbox that is there.
    fn reading(&self, path: &str) {
        if self.server.lock().mailboxes.contains_key(path) {
            call_hook!(self.server, on_read, &self.server, path);
        }
    }

    /// A command that names messages by UID runs only in a mailbox that has the caller's
    /// UIDVALIDITY, as the adapter refuses it otherwise. That is looked at when the command
    /// applies, after the hooks another client's change lands in: a rebuild cannot come between
    /// the two on a server.
    fn selected<A>(
        &self,
        path: &str,
        uid_validity: UidValidity,
        run: impl FnOnce(&mut State) -> A,
    ) -> Result<A, MailError> {
        let mut state = self.server.lock();

        match state.mailboxes.get(path) {
            Some(mailbox) if mailbox.uid_validity == uid_validity => Ok(run(&mut state)),
            _ => Err(missing(path)),
        }
    }

    /// A command that changes mail. One that files messages into a mailbox that is gone is
    /// refused, as a server answers `NO` to it.
    fn changing(
        &self,
        call: &str,
        path: &str,
        uid_validity: UidValidity,
        destination: Option<&str>,
        apply: impl FnOnce(&mut State),
    ) -> Result<(), MailError> {
        call_hook!(self.server, before_command, &self.server, call);

        if destination.is_some_and(|to| !self.server.lock().mailboxes.contains_key(to)) {
            return Err(MailError::Protocol {
                account_id: account_id(),
                message: "The mail server refused the request".to_owned(),
            });
        }

        self.selected(path, uid_validity, |state| {
            state.calls.push(call.to_owned());
            apply(state);
        })?;

        if call_hook!(self.server, lose_answer, &self.server, call) == Some(true) {
            return Err(dropped());
        }

        Ok(())
    }

    fn copy_into(&self, state: &mut State, path: &str, uids: &[Uid], destination: &str) {
        for uid in uids {
            let Some(stored) = state.mailbox(path).messages.get(uid) else {
                continue;
            };
            let mut message = stored.message.clone();

            match self.server.gmail_all_mail {
                Some(all_mail) if destination == "INBOX" => {
                    let labels = message.gmail_labels.get_or_insert_default();

                    if !labels.iter().any(|label| label == "\\Inbox") {
                        labels.push("\\Inbox".to_owned());
                    }

                    state.deliver(all_mail, message);
                }
                _ => {
                    state.deliver(destination, message);
                }
            }
        }
    }
}

fn dropped() -> MailError {
    MailError::Connection {
        account_id: account_id(),
        message: "The connection to the mail server failed".to_owned(),
    }
}

fn missing(path: &str) -> MailError {
    MailError::MailboxMissing {
        account_id: account_id(),
        path: path.to_owned(),
    }
}

const fn verb(operation: StoreOperation) -> &'static str {
    match operation {
        StoreOperation::Add => "add",
        StoreOperation::Remove => "remove",
    }
}

fn stored(current: &[String], operation: StoreOperation, items: &[String]) -> Vec<String> {
    let mut next = current.to_vec();

    match operation {
        StoreOperation::Add => {
            for item in items {
                if !next.contains(item) {
                    next.push(item.clone());
                }
            }
        }
        StoreOperation::Remove => next.retain(|item| !items.contains(item)),
    }

    next
}

fn search_kind(search: &MailboxSearch) -> &'static str {
    match search {
        MailboxSearch::All => "all",
        MailboxSearch::GmailMessage { .. } => "gmailMessage",
        MailboxSearch::GmailRaw { .. } => "gmailRaw",
        MailboxSearch::GmailThread { .. } => "gmailThread",
        MailboxSearch::Header { .. } => "header",
        MailboxSearch::Text { .. } => "text",
        MailboxSearch::UidRange { .. } => "uidRange",
    }
}

/// Only the searches the engine's rules make: by UID, or for everything.
fn search_mailbox(mailbox: &FakeMailbox, search: &MailboxSearch) -> Vec<Uid> {
    let uids = mailbox.messages.keys().copied();

    match search {
        MailboxSearch::All => uids.collect(),
        MailboxSearch::UidRange { from, to } => {
            uids.filter(|uid| (from..=to).contains(&uid)).collect()
        }
        other => panic!("the fake server does not answer {other:?}"),
    }
}

impl ImapSession for FakeSession {
    fn capabilities(&self) -> &HashSet<String> {
        &self.server.capabilities
    }

    fn is_usable(&self) -> bool {
        true
    }

    fn append<'a>(
        &'a mut self,
        _path: &'a str,
        _message: &'a [u8],
        _flags: &'a [String],
    ) -> Fut<'a, Result<(), MailError>> {
        panic!("none of these rules file a message themselves")
    }

    fn copy<'a>(
        &'a mut self,
        path: &'a str,
        uid_validity: UidValidity,
        uids: &'a [Uid],
        destination: &'a str,
    ) -> Fut<'a, Result<(), MailError>> {
        Box::pin(async move {
            self.changing(
                &format!("copy {path} -> {destination}"),
                path,
                uid_validity,
                Some(destination),
                |state| self.copy_into(state, path, uids, destination),
            )
        })
    }

    fn create_mailbox<'a>(&'a mut self, path: &'a str) -> Fut<'a, Result<(), MailError>> {
        Box::pin(async move {
            self.server.lock().calls.push(format!("create {path}"));
            self.server.add_mailbox(path);

            Ok(())
        })
    }

    fn delete_mailbox<'a>(&'a mut self, path: &'a str) -> Fut<'a, Result<(), MailError>> {
        Box::pin(async move {
            self.server.lock().calls.push(format!("delete {path}"));
            self.server.remove_mailbox(path);

            Ok(())
        })
    }

    fn expunge<'a>(
        &'a mut self,
        path: &'a str,
        uid_validity: UidValidity,
        uids: &'a [Uid],
    ) -> Fut<'a, Result<(), MailError>> {
        Box::pin(async move {
            self.changing(
                &format!("expunge {path}"),
                path,
                uid_validity,
                None,
                |state| {
                    let messages = &mut state.mailbox(path).messages;
                    messages.retain(|uid, _| !uids.contains(uid));
                },
            )
        })
    }

    fn fetch<'a>(
        &'a mut self,
        path: &'a str,
        uid_validity: UidValidity,
        selection: &'a UidSelection,
        fields: &'a FetchFields,
        changed_since: Option<ModSeq>,
    ) -> Fut<'a, Result<Vec<FetchedMessage>, MailError>> {
        Box::pin(async move {
            if call_hook!(self.server, drop_fetch, path, selection) == Some(true) {
                return Err(dropped());
            }

            self.reading(path);
            let has_modseq = self.server.has_condstore();

            self.selected(path, uid_validity, |state| {
                state.calls.push(format!("fetch {path}"));
                state.fetches.push(FetchCall {
                    changed_since,
                    fields: fields.clone(),
                    path: path.to_owned(),
                    selection: selection.clone(),
                });

                state
                    .mailbox(path)
                    .messages
                    .iter()
                    .filter(|(uid, _)| match selection {
                        UidSelection::Range { from, to } => {
                            *uid >= from && to.is_none_or(|to| **uid <= to)
                        }
                        UidSelection::Uids(uids) => uids.contains(uid),
                    })
                    .filter(|(_, stored)| changed_since.is_none_or(|since| stored.modseq > since))
                    .filter(|(_, stored)| {
                        fields.sections.is_empty() || !stored.message.withholds_sections
                    })
                    .map(|(uid, stored)| to_fetched(*uid, stored, fields, has_modseq))
                    .collect()
            })
        })
    }

    fn fetch_section<'a>(
        &'a mut self,
        path: &'a str,
        uid_validity: UidValidity,
        uid: Uid,
        section: &'a str,
        _max_bytes: u64,
    ) -> Fut<'a, Result<Option<Vec<u8>>, MailError>> {
        Box::pin(async move {
            self.selected(path, uid_validity, |state| {
                let stored = state.mailbox(path).messages.get(&uid)?;
                stored.message.sections.get(section).cloned()
            })
        })
    }

    fn has_message<'a>(
        &'a mut self,
        _path: &'a str,
        _search: &'a MailboxSearch,
    ) -> Fut<'a, Result<bool, MailError>> {
        panic!("none of these rules ask whether mail is there")
    }

    fn list_mailboxes(&mut self) -> Fut<'_, Result<Vec<ImapMailbox>, MailError>> {
        Box::pin(async move {
            let state = self.server.lock();

            Ok(state
                .mailboxes
                .values()
                .filter(|mailbox| !state.unlisted.contains(&mailbox.info.path))
                .map(|mailbox| mailbox.info.clone())
                .collect())
        })
    }

    fn move_messages<'a>(
        &'a mut self,
        path: &'a str,
        uid_validity: UidValidity,
        uids: &'a [Uid],
        destination: &'a str,
    ) -> Fut<'a, Result<(), MailError>> {
        Box::pin(async move {
            self.changing(
                &format!("move {path} -> {destination}"),
                path,
                uid_validity,
                Some(destination),
                |state| {
                    self.copy_into(state, path, uids, destination);
                    let messages = &mut state.mailbox(path).messages;
                    messages.retain(|uid, _| !uids.contains(uid));
                },
            )
        })
    }

    fn rename_mailbox<'a>(
        &'a mut self,
        path: &'a str,
        destination: &'a str,
    ) -> Fut<'a, Result<(), MailError>> {
        Box::pin(async move {
            let call = format!("rename {path} -> {destination}");
            self.server.lock().calls.push(call);
            self.server.rename_mailbox(path, destination);

            Ok(())
        })
    }

    fn search<'a>(
        &'a mut self,
        path: &'a str,
        uid_validity: UidValidity,
        search: &'a MailboxSearch,
    ) -> Fut<'a, Result<Vec<Uid>, MailError>> {
        Box::pin(async move {
            self.reading(path);
            self.selected(path, uid_validity, |state| {
                let call = format!("search {path} {}", search_kind(search));
                state.calls.push(call);
                search_mailbox(state.mailbox(path), search)
            })
        })
    }

    fn set_gmail_labels<'a>(
        &'a mut self,
        path: &'a str,
        uid_validity: UidValidity,
        uids: &'a [Uid],
        operation: StoreOperation,
        labels: &'a [String],
    ) -> Fut<'a, Result<(), MailError>> {
        Box::pin(async move {
            let call = format!("label {path} {} {}", verb(operation), labels.join(" "));
            self.changing(&call, path, uid_validity, None, |state| {
                for uid in uids {
                    if let Some(held) = state.mailbox(path).messages.get(uid) {
                        let current = held.message.gmail_labels.as_deref().unwrap_or_default();
                        let next = stored(current, operation, labels);
                        state.set_gmail_labels(path, *uid, next);
                    }
                }
            })
        })
    }

    fn set_flags<'a>(
        &'a mut self,
        path: &'a str,
        uid_validity: UidValidity,
        uids: &'a [Uid],
        operation: StoreOperation,
        flags: &'a [String],
    ) -> Fut<'a, Result<(), MailError>> {
        Box::pin(async move {
            let call = format!("store {path} {} {}", verb(operation), flags.join(" "));
            self.changing(&call, path, uid_validity, None, |state| {
                for uid in uids {
                    if let Some(held) = state.mailbox(path).messages.get(uid) {
                        let next = stored(&held.message.flags, operation, flags);
                        state.set_flags(path, *uid, next);
                    }
                }
            })
        })
    }

    fn status<'a>(&'a mut self, path: &'a str) -> Fut<'a, Result<MailboxState, MailError>> {
        Box::pin(async move {
            match call_hook!(self.server, fail_status, path).flatten() {
                Some(StatusFailure::Dropped) => return Err(dropped()),
                Some(StatusFailure::Refused) => return Err(missing(path)),
                None => {}
            }

            if !self.server.lock().mailboxes.contains_key(path) {
                return Err(missing(path));
            }

            self.server.lock().statuses.push(path.to_owned());
            call_hook!(self.server, on_status, &self.server, path);
            // A hook that ends the work around this call, as a disconnect does, takes effect here.
            tokio::task::yield_now().await;

            let mut state = self.server.lock();
            let miscounted = state.miscounted_unseen;
            let mailbox = state.mailbox(path);
            let unseen = mailbox
                .messages
                .values()
                .filter(|held| !held.message.flags.iter().any(|flag| flag == "\\Seen"))
                .count();

            Ok(MailboxState {
                highest_modseq: self
                    .server
                    .has_condstore()
                    .then_some(mailbox.highest_modseq),
                messages: u32::try_from(mailbox.messages.len()).expect("a small mailbox"),
                path: path.to_owned(),
                uid_next: mailbox.uid_next,
                uid_validity: mailbox.uid_validity,
                unseen: Some(u32::try_from(unseen).expect("a small mailbox") + miscounted),
            })
        })
    }

    fn watch<'a>(
        &'a mut self,
        path: &'a str,
        options: WatchOptions,
    ) -> Fut<'a, Result<WatchOutcome, MailError>> {
        Box::pin(async move {
            let (report, mut reported) = oneshot::channel();
            let watching = {
                let mut state = self.server.lock();
                state.next_watcher += 1;
                let id = state.next_watcher;
                state.calls.push(format!("watch {path}"));
                state.watches.push(path.to_owned());
                state.watchers.push(Watcher {
                    id,
                    path: path.to_owned(),
                    report,
                });

                if let Some(began) = state.watch_began.take() {
                    // Fails only when the test stopped caring.
                    let _ = began.send(());
                }

                Watching {
                    id,
                    server: self.server.clone(),
                }
            };

            let outcome = tokio::select! {
                biased;
                outcome = &mut reported => outcome.unwrap_or(WatchOutcome::Quiet),
                () = options.stop.cancelled() => WatchOutcome::Quiet,
                () = tokio::time::sleep(options.max) => WatchOutcome::Quiet,
            };
            drop(watching);

            Ok(outcome)
        })
    }

    fn close(self: Box<Self>) -> Fut<'static, ()> {
        Box::pin(async {})
    }
}

/// A wait's place among the server's watchers, given up when it ends however it ends.
struct Watching {
    id: u64,
    server: FakeImapServer,
}

impl Drop for Watching {
    fn drop(&mut self) {
        self.server
            .lock()
            .watchers
            .retain(|watcher| watcher.id != self.id);
    }
}

/// Every session is moved between threads by the engine's runtime.
const _: fn() = || {
    fn is_send<T: Send>() {}
    is_send::<FakeSession>();
    is_send::<Arc<FakeImapServer>>();
};
