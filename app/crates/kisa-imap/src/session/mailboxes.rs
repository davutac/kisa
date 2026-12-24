//! Calls about whole mailboxes: selecting, listing, counting, creating.

use kisa_mail::ids::UidValidity;
use kisa_mail::session::{ImapMailbox, MailboxState};

use super::Session;
use crate::command::{Command, to_flag};
use crate::connection::Selected;
use crate::failure::{Failure, Refusal};
use crate::limits;
use crate::response::Response;
use crate::roles::{Listed, to_mailboxes};
use crate::wire::{Token, tokens};

/// Whether a call changes messages. Selecting a mailbox to read leaves `\Recent` alone and lets
/// nothing in it be changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Access {
    Read,
    Write,
}

impl Session {
    /// Selects `path` unless it is selected already.
    ///
    /// With a `uid_validity`, a mailbox under any other one is not opened: the UIDs the caller
    /// means name other messages there, or none. The server tells it when a mailbox is
    /// selected, so this costs no command. A selection can be older than a rebuild the caller
    /// already knows of from a `STATUS`, so one that differs is made once more before it is
    /// refused.
    pub(super) async fn open(
        &mut self,
        path: &str,
        access: Access,
        uid_validity: Option<UidValidity>,
    ) -> Result<(), Failure> {
        let path = self.namespace.resolve(path).into_owned();
        let is_read_only = access == Access::Read;
        let is_open = self
            .connection()?
            .selected
            .as_ref()
            .is_some_and(|open| open.path == path && open.is_read_only == is_read_only);

        if !is_open {
            self.select(&path, is_read_only).await?;
        }

        if uid_validity.is_some() && self.selected_validity() != uid_validity {
            self.select(&path, is_read_only).await?;

            if self.selected_validity() != uid_validity {
                return Err(Failure::MailboxMissing);
            }
        }

        Ok(())
    }

    fn selected_validity(&self) -> Option<UidValidity> {
        self.connection.selected.as_ref()?.uid_validity
    }

    async fn select(&mut self, path: &str, is_read_only: bool) -> Result<(), Failure> {
        let name = if is_read_only { "EXAMINE" } else { "SELECT" };
        let command = Command::new(name).string(&self.connection.names.encode(path))?;
        let mut selected = Selected {
            path: path.to_owned(),
            is_read_only,
            ..Selected::default()
        };

        // From here on nothing is selected until the server says so, even if it refuses.
        self.connection()?.selected = None;

        let opened = self
            .connection
            .run_with(command, &mut |response| {
                read_selected(response, &mut selected);
                Ok(())
            })
            .await;

        match opened {
            Ok(()) => {
                self.connection.selected = Some(selected);
                Ok(())
            }
            // The server may refuse a mailbox for other reasons than that it is gone.
            Err(Failure::Refused(Refusal::No)) if !self.exists(path).await? => {
                Err(Failure::MailboxMissing)
            }
            Err(failure) => Err(failure),
        }
    }

    /// Whether the server lists `path`. A mailbox counts as there when the server will not say.
    async fn exists(&mut self, path: &str) -> Result<bool, Failure> {
        // A `%` or `*` in the path matches other mailboxes too.
        match self.list_folders(path).await {
            Ok(folders) => Ok(folders.iter().any(|folder| {
                self.namespace.resolve(&folder.path) == path
                    && !folder
                        .flags
                        .iter()
                        .any(|flag| flag.eq_ignore_ascii_case("\\NonExistent"))
            })),
            Err(Failure::Refused(_)) => Ok(true),
            Err(failure) => Err(failure),
        }
    }

    pub(super) async fn list(&mut self) -> Result<Vec<ImapMailbox>, Failure> {
        let folders = self.list_folders("*").await?;

        Ok(to_mailboxes(folders, self.connection.has("SPECIAL-USE")))
    }

    async fn list_folders(&mut self, pattern: &str) -> Result<Vec<Listed>, Failure> {
        let connection = self.connection()?;

        // A server may leave roles out of a plain LIST (RFC 6154, section 2).
        if connection.has("SPECIAL-USE") && connection.has("LIST-EXTENDED") {
            match self.list_with(pattern, true).await {
                Err(Failure::Refused(Refusal::Bad)) => {}
                listed => return listed,
            }
        }

        self.list_with(pattern, false).await
    }

    async fn list_with(
        &mut self,
        pattern: &str,
        asks_for_roles: bool,
    ) -> Result<Vec<Listed>, Failure> {
        let names = self.connection.names;
        let mut command = Command::new("LIST")
            .string("")?
            .string(&names.encode(pattern))?;
        let mut folders = Vec::new();
        let mut bytes = 0_usize;

        if asks_for_roles {
            command = command.word("RETURN (SPECIAL-USE)");
        }

        self.connection
            .run_with(command, &mut |response| {
                let Response::Data { name, values } = response else {
                    return Ok(());
                };
                if !name.eq_ignore_ascii_case(b"LIST") {
                    return Ok(());
                }

                bytes = bytes.saturating_add(values.len());
                if folders.len() >= limits::COLLECTED_ROWS || bytes > limits::COLLECTED_BYTES {
                    return Err(Failure::Unreadable);
                }

                match tokens(values).ok().and_then(|values| read_listed(&values)) {
                    Some(mut folder) => {
                        folder.path = names.decode(&folder.path);
                        folders.push(tidy(folder));
                    }
                    None => tracing::warn!("skipped a listed mailbox"),
                }
                Ok(())
            })
            .await?;

        Ok(folders)
    }

    pub(super) async fn read_status(&mut self, path: &str) -> Result<MailboxState, Failure> {
        let resolved = self.namespace.resolve(path).into_owned();
        let connection = self.connection()?;
        let keeps_modseq = connection.has("CONDSTORE") || connection.has("QRESYNC");
        let items = if keeps_modseq {
            "(MESSAGES UIDNEXT UIDVALIDITY UNSEEN HIGHESTMODSEQ)"
        } else {
            "(MESSAGES UIDNEXT UIDVALIDITY UNSEEN)"
        };
        let command = Command::new("STATUS")
            .string(&connection.names.encode(&resolved))?
            .word(items);
        let mut answer = None;

        let asked = connection
            .run_with(command, &mut |response| {
                if let Response::Data { name, values } = response
                    && name.eq_ignore_ascii_case(b"STATUS")
                {
                    answer = tokens(values)
                        .ok()
                        .and_then(|values| read_status(path, &values));
                }
                Ok(())
            })
            .await;

        match asked {
            // An answer without the count, the next UID or the UIDVALIDITY is no answer. Read
            // as an empty mailbox it would let a folder be deleted as empty, and as a first UID
            // it would be saved as progress.
            Ok(()) => answer.ok_or(Failure::MailboxMissing),
            // Only a refusal says anything about the mailbox: a pass goes on without a mailbox
            // that will not open, and must not go on without a connection.
            Err(Failure::Refused(_)) => Err(Failure::MailboxMissing),
            Err(failure) => Err(failure),
        }
    }

    pub(super) async fn create(&mut self, path: &str) -> Result<(), Failure> {
        let path = self.namespace.resolve(path).into_owned();
        let encoded = self.connection()?.names.encode(&path).into_owned();
        let command = Command::new("CREATE").string(&encoded)?;

        match self.connection.run(command).await {
            Ok(()) => {}
            Err(Failure::Refused(Refusal::AlreadyExists)) => return Ok(()),
            Err(failure) => return Err(failure),
        }

        // Other programs show only what is subscribed. The mailbox is there either way.
        let command = Command::new("SUBSCRIBE").string(&encoded)?;
        let _ = self.connection.run(command).await;
        Ok(())
    }

    pub(super) async fn delete(&mut self, path: &str) -> Result<(), Failure> {
        let path = self.namespace.resolve(path).into_owned();
        self.leave_mailbox(&path).await?;

        let connection = self.connection()?;
        let command = Command::new("DELETE").string(&connection.names.encode(&path))?;
        connection.run(command).await
    }

    pub(super) async fn rename(&mut self, path: &str, destination: &str) -> Result<(), Failure> {
        let path = self.namespace.resolve(path).into_owned();
        let destination = self.namespace.resolve(destination).into_owned();
        self.leave_mailbox(&path).await?;

        let connection = self.connection()?;
        let command = Command::new("RENAME")
            .string(&connection.names.encode(&path))?
            .string(&connection.names.encode(&destination))?;
        connection.run(command).await
    }

    /// Deselects `path`, since many servers will not delete or rename a selected mailbox.
    ///
    /// `CLOSE` removes every message marked `\Deleted` from a mailbox selected for writing,
    /// also those another program marked and kept. So without `UNSELECT` it is selected for
    /// reading first, which leaves nothing for `CLOSE` to remove.
    async fn leave_mailbox(&mut self, path: &str) -> Result<(), Failure> {
        let Some(open) = self.connection()?.selected.clone() else {
            return Ok(());
        };
        if open.path != path {
            return Ok(());
        }

        let name = if self.connection.has("UNSELECT") {
            "UNSELECT"
        } else {
            if !open.is_read_only {
                self.select(path, true).await?;
            }
            "CLOSE"
        };

        match self.connection.run(Command::new(name)).await {
            Ok(()) => self.connection.selected = None,
            // The server decides then whether what follows can be done.
            Err(Failure::Refused(_)) => {}
            Err(failure) => return Err(failure),
        }
        Ok(())
    }

    pub(super) async fn append_message(
        &mut self,
        path: &str,
        message: &[u8],
        flags: &[String],
    ) -> Result<(), Failure> {
        let path = self.namespace.resolve(path).into_owned();
        let connection = self.connection()?;
        let limit = connection
            .capabilities()
            .iter()
            .find_map(|name| name.strip_prefix("APPENDLIMIT=")?.parse::<usize>().ok());

        if limit.is_some_and(|limit| message.len() > limit) {
            return Err(Failure::Refused(Refusal::No));
        }

        let flags: Vec<String> = flags.iter().filter_map(|flag| to_flag(flag)).collect();
        let is_binary = connection.has("BINARY") && message.contains(&0);
        let mut command = Command::new("APPEND").string(&connection.names.encode(&path))?;

        if !flags.is_empty() {
            command = command.word(&format!("({})", flags.join(" ")));
        }

        connection.run(command.message(message, is_binary)).await
    }
}

fn read_selected(response: &Response<'_>, selected: &mut Selected) {
    match response {
        Response::Exists(count) => selected.exists = *count,
        Response::Expunge => selected.exists = selected.exists.saturating_sub(1),
        Response::Status(reply) => {
            let Some(code) = reply.code else { return };

            if code.is("UIDVALIDITY") {
                selected.uid_validity = code.number().or(selected.uid_validity);
            } else if code.is("NOMODSEQ") {
                selected.has_no_modseq = true;
            } else if code.is("PERMANENTFLAGS") {
                selected.permanent_flags = code
                    .tokens()
                    .ok()
                    .and_then(|values| read_flags(values.first()?));
            }
        }
        _ => {}
    }
}

fn read_flags(token: &Token<'_>) -> Option<Vec<String>> {
    let flags = token.list()?.iter().filter_map(Token::text);

    Some(flags.map(Into::into).collect())
}

/// Reads `(\Flag …) "/" name`.
fn read_listed(values: &[Token<'_>]) -> Option<Listed> {
    let [flags, delimiter, path, ..] = values else {
        return None;
    };

    Some(Listed {
        flags: read_flags(flags)?,
        delimiter: delimiter.text().unwrap_or_default().into(),
        path: path.text()?.into(),
    })
}

/// Undoes what some servers do to a path that other calls cannot use.
fn tidy(mut folder: Listed) -> Listed {
    if !folder.delimiter.is_empty()
        && let Some(path) = folder.path.strip_prefix(&folder.delimiter)
    {
        folder.path = path.to_owned();
    }
    if folder.path.eq_ignore_ascii_case("INBOX") {
        folder.path = "INBOX".into();
    }

    let is_missing = |flag: &String| flag.eq_ignore_ascii_case("\\NonExistent");
    if folder.flags.iter().any(is_missing) {
        folder.flags.push("\\Noselect".into());
    }

    folder
        .flags
        .retain(|flag| !flag.eq_ignore_ascii_case("\\Subscribed"));
    folder
}

/// Reads `mailbox (NAME value NAME value …)`. `None` when something the port needs is missing.
fn read_status(path: &str, values: &[Token<'_>]) -> Option<MailboxState> {
    let items = values.get(1)?.list()?;
    let value = |name: &str| {
        items
            .as_chunks()
            .0
            .iter()
            .find(|[key, _]| key.is_atom(name))
            .map(|[_, value]| value)
    };

    Some(MailboxState {
        // A server that keeps mod-sequences answers 0 for a mailbox without any (RFC 7162).
        // That is none, not one that never rises.
        highest_modseq: value("HIGHESTMODSEQ")
            .and_then(Token::number)
            .filter(|&modseq| modseq > 0),
        messages: value("MESSAGES")?.number()?,
        path: path.to_owned(),
        uid_next: value("UIDNEXT")?.number()?,
        uid_validity: value("UIDVALIDITY")?.number()?,
        unseen: value("UNSEEN").and_then(Token::number),
    })
}
