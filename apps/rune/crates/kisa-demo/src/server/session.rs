//! One client's connection to a server.

use std::collections::HashSet;
use std::sync::Arc;

use kisa_mail::ids::{AccountId, ModSeq, Uid, UidValidity};
use kisa_mail::session::{
    FetchFields, FetchedMessage, ImapMailbox, ImapSession, MailboxSearch, MailboxState,
    StoreOperation, UidSelection, WatchOptions, WatchOutcome,
};
use kisa_mail::{Fut, MailError};
use tokio_util::sync::CancellationToken;

use super::mailbox::apply;
use super::state::State;
use super::{Command, Delivery, Failure, Folder, MemoryServer, Message, now};

pub struct MemorySession {
    /// Cancelled when the server drops its connections.
    connection: CancellationToken,
    /// False while a command is under way, so that one abandoned halfway leaves it false.
    is_idle: bool,
    server: MemoryServer,
}

impl MemorySession {
    pub(super) fn new(server: MemoryServer) -> Self {
        let connection = server.lock().connections.clone();

        Self {
            connection,
            is_idle: true,
            server,
        }
    }

    fn lost(&self) -> MailError {
        MailError::Connection {
            account_id: self.server.account_id.clone(),
            message: "The connection to the mail server failed".to_owned(),
        }
    }

    /// Lets the hooks at a command. Answers with the failure that is to follow once the command is
    /// carried out, or fails when it is not to be.
    async fn begin(&mut self, command: &Command) -> Result<Option<Failure>, MailError> {
        if !self.is_usable() {
            return Err(self.lost());
        }

        self.is_idle = false;
        let failure = tokio::select! {
            biased;
            () = self.connection.cancelled() => Some(Failure::Dropped),
            failure = self.server.admit(command) => failure,
        };
        let account_id = self.server.account_id.clone();

        let refusal = match failure {
            None | Some(Failure::AnswerLost | Failure::DroppedAfter(_)) => return Ok(failure),
            Some(Failure::Dropped) => return Err(self.lost()),
            // A server that stops taking the credentials ends the connection.
            Some(Failure::SignInRefused) => return Err(sign_in_refused(account_id)),
            Some(Failure::MailboxMissing) => MailError::MailboxMissing {
                account_id,
                path: command.path().unwrap_or_default().to_owned(),
            },
            Some(Failure::Refused) => self.server.lock().refused(),
            Some(Failure::Throttled { retry_after }) => MailError::Throttled {
                account_id,
                message: "The mail server asked Kisa to slow down".to_owned(),
                retry_after,
            },
        };
        self.is_idle = true;

        Err(refusal)
    }

    /// Carries out a command. `act` is given the messages to change, which are fewer than the
    /// command names when the connection is to be lost partway.
    async fn run<A>(
        &mut self,
        command: Command,
        act: impl FnOnce(&mut State, &[Uid]) -> Result<A, MailError>,
    ) -> Result<A, MailError> {
        let failure = self.begin(&command).await?;
        let uids = command.uids();
        let reached = match failure {
            Some(Failure::DroppedAfter(count)) => &uids[..count.min(uids.len())],
            _ => uids,
        };
        let answer = {
            let mut state = self.server.lock();
            let answer = act(&mut state, reached);

            if answer.is_ok() {
                state.record(&command);
            }

            answer
        };

        if failure.is_some() {
            return Err(self.lost());
        }

        self.is_idle = true;

        answer
    }
}

pub(super) fn sign_in_refused(account_id: AccountId) -> MailError {
    MailError::Auth {
        account_id,
        message: "The mail server refused the account's sign-in".to_owned(),
    }
}

impl ImapSession for MemorySession {
    fn capabilities(&self) -> &HashSet<String> {
        &self.server.capabilities
    }

    fn is_usable(&self) -> bool {
        self.is_idle && !self.connection.is_cancelled()
    }

    fn append<'a>(
        &'a mut self,
        path: &'a str,
        message: &'a [u8],
        flags: &'a [String],
    ) -> Fut<'a, Result<(), MailError>> {
        let command = Command::Append {
            path: path.to_owned(),
            flags: flags.to_vec(),
            message: Arc::from(message),
        };

        Box::pin(self.run(command, move |state, _| {
            let delivery = Delivery {
                flags: flags.to_vec(),
                internal_date: now(),
                ..Delivery::default()
            };

            state
                .file(path, Message::parse(message), delivery)
                .map(|_| ())
        }))
    }

    fn copy<'a>(
        &'a mut self,
        path: &'a str,
        uid_validity: UidValidity,
        uids: &'a [Uid],
        destination: &'a str,
    ) -> Fut<'a, Result<(), MailError>> {
        let command = Command::Copy {
            path: path.to_owned(),
            uids: uids.to_vec(),
            destination: destination.to_owned(),
        };

        Box::pin(self.run(command, move |state, uids| {
            state.copy(path, uid_validity, uids, destination, false)
        }))
    }

    fn create_mailbox<'a>(&'a mut self, path: &'a str) -> Fut<'a, Result<(), MailError>> {
        let command = Command::Create {
            path: path.to_owned(),
        };

        Box::pin(self.run(command, move |state, _| {
            if state.has_mailbox(path) {
                return Err(state.refused());
            }

            state.add_mailbox(Folder::named(path));

            Ok(())
        }))
    }

    fn delete_mailbox<'a>(&'a mut self, path: &'a str) -> Fut<'a, Result<(), MailError>> {
        let command = Command::Delete {
            path: path.to_owned(),
        };

        Box::pin(self.run(command, move |state, _| {
            state.mailbox(path)?;
            state.remove_mailbox(path);

            Ok(())
        }))
    }

    fn expunge<'a>(
        &'a mut self,
        path: &'a str,
        uid_validity: UidValidity,
        uids: &'a [Uid],
    ) -> Fut<'a, Result<(), MailError>> {
        let command = Command::Expunge {
            path: path.to_owned(),
            uids: uids.to_vec(),
        };

        Box::pin(self.run(command, move |state, uids| {
            state.selected(path, uid_validity)?;
            state.remove(path, uids)
        }))
    }

    fn fetch<'a>(
        &'a mut self,
        path: &'a str,
        uid_validity: UidValidity,
        selection: &'a UidSelection,
        fields: &'a FetchFields,
        changed_since: Option<ModSeq>,
    ) -> Fut<'a, Result<Vec<FetchedMessage>, MailError>> {
        let command = Command::Fetch {
            path: path.to_owned(),
            selection: selection.clone(),
            fields: fields.clone(),
            changed_since,
        };

        Box::pin(self.run(command, move |state, _| {
            let has_condstore = state.has_condstore;
            let mailbox = state.selected(path, uid_validity)?;

            Ok(mailbox.fetch(selection, fields, changed_since, has_condstore))
        }))
    }

    fn fetch_section<'a>(
        &'a mut self,
        path: &'a str,
        uid_validity: UidValidity,
        uid: Uid,
        section: &'a str,
        max_bytes: u64,
    ) -> Fut<'a, Result<Option<Vec<u8>>, MailError>> {
        let command = Command::FetchSection {
            path: path.to_owned(),
            uid,
            section: section.to_owned(),
        };

        Box::pin(self.run(command, move |state, _| {
            let bytes = state.selected(path, uid_validity)?.section(uid, section);
            let limit = usize::try_from(max_bytes).unwrap_or(usize::MAX);

            Ok(bytes.map(|bytes| bytes[..bytes.len().min(limit)].to_vec()))
        }))
    }

    fn has_message<'a>(
        &'a mut self,
        path: &'a str,
        search: &'a MailboxSearch,
    ) -> Fut<'a, Result<bool, MailError>> {
        let command = Command::HasMessage {
            path: path.to_owned(),
            search: search.clone(),
        };

        Box::pin(self.run(command, move |state, _| {
            Ok(!state.mailbox(path)?.search(search).is_empty())
        }))
    }

    fn list_mailboxes(&mut self) -> Fut<'_, Result<Vec<ImapMailbox>, MailError>> {
        Box::pin(self.run(Command::List, |state, _| {
            Ok(state
                .mailboxes
                .iter()
                .filter(|mailbox| !state.unlisted.contains(&mailbox.info.path))
                .map(|mailbox| mailbox.info.clone())
                .collect())
        }))
    }

    fn move_messages<'a>(
        &'a mut self,
        path: &'a str,
        uid_validity: UidValidity,
        uids: &'a [Uid],
        destination: &'a str,
    ) -> Fut<'a, Result<(), MailError>> {
        let command = Command::Move {
            path: path.to_owned(),
            uids: uids.to_vec(),
            destination: destination.to_owned(),
        };

        Box::pin(self.run(command, move |state, uids| {
            state.copy(path, uid_validity, uids, destination, true)
        }))
    }

    fn rename_mailbox<'a>(
        &'a mut self,
        path: &'a str,
        destination: &'a str,
    ) -> Fut<'a, Result<(), MailError>> {
        let command = Command::Rename {
            path: path.to_owned(),
            destination: destination.to_owned(),
        };

        Box::pin(self.run(command, move |state, _| {
            if !state.has_mailbox(path) || state.has_mailbox(destination) {
                return Err(state.refused());
            }

            state.rename_mailbox(path, destination);

            Ok(())
        }))
    }

    fn search<'a>(
        &'a mut self,
        path: &'a str,
        uid_validity: UidValidity,
        search: &'a MailboxSearch,
    ) -> Fut<'a, Result<Vec<Uid>, MailError>> {
        let command = Command::Search {
            path: path.to_owned(),
            search: search.clone(),
        };

        Box::pin(self.run(command, move |state, _| {
            Ok(state.selected(path, uid_validity)?.search(search))
        }))
    }

    fn set_gmail_labels<'a>(
        &'a mut self,
        path: &'a str,
        uid_validity: UidValidity,
        uids: &'a [Uid],
        operation: StoreOperation,
        labels: &'a [String],
    ) -> Fut<'a, Result<(), MailError>> {
        let command = Command::SetGmailLabels {
            path: path.to_owned(),
            uids: uids.to_vec(),
            operation,
            labels: labels.to_vec(),
        };

        Box::pin(self.run(command, move |state, uids| {
            state.selected(path, uid_validity)?;

            uids.iter().try_for_each(|uid| {
                state.change_labels(path, *uid, |held| apply(held, operation, labels))
            })
        }))
    }

    fn set_flags<'a>(
        &'a mut self,
        path: &'a str,
        uid_validity: UidValidity,
        uids: &'a [Uid],
        operation: StoreOperation,
        flags: &'a [String],
    ) -> Fut<'a, Result<(), MailError>> {
        let command = Command::SetFlags {
            path: path.to_owned(),
            uids: uids.to_vec(),
            operation,
            flags: flags.to_vec(),
        };

        Box::pin(self.run(command, move |state, uids| {
            state.selected(path, uid_validity)?;

            uids.iter().try_for_each(|uid| {
                state.change_flags(path, *uid, |held| apply(held, operation, flags))
            })
        }))
    }

    fn status<'a>(&'a mut self, path: &'a str) -> Fut<'a, Result<MailboxState, MailError>> {
        let command = Command::Status {
            path: path.to_owned(),
        };

        Box::pin(self.run(command, move |state, _| state.status(path)))
    }

    fn watch<'a>(
        &'a mut self,
        path: &'a str,
        options: WatchOptions,
    ) -> Fut<'a, Result<WatchOutcome, MailError>> {
        Box::pin(async move {
            let command = Command::Watch {
                path: path.to_owned(),
            };
            let (id, mut reported) = self
                .run(command, |state, _| {
                    state.mailbox(path)?;

                    Ok(state.add_watcher(path))
                })
                .await?;
            self.is_idle = false;
            let watching = Watching {
                id,
                server: self.server.clone(),
            };

            let outcome = tokio::select! {
                biased;
                () = self.connection.cancelled() => return Err(self.lost()),
                outcome = &mut reported => outcome.unwrap_or(WatchOutcome::Quiet),
                () = options.stop.cancelled() => WatchOutcome::Quiet,
                () = tokio::time::sleep(options.max) => WatchOutcome::Quiet,
            };
            drop(watching);
            self.is_idle = true;

            Ok(outcome)
        })
    }

    fn close(mut self: Box<Self>) -> Fut<'static, ()> {
        Box::pin(async move {
            // A connection that is lost, or fails to sign out, is closed all the same.
            let _ = self.run(Command::SignOut, |_, _| Ok(())).await;
        })
    }
}

/// A wait's place among the server's watchers, given up when it ends however it ends.
struct Watching {
    id: u64,
    server: MemoryServer,
}

impl Drop for Watching {
    fn drop(&mut self) {
        self.server.lock().remove_watcher(self.id);
    }
}
