//! Calls about messages in a mailbox.

use kisa_mail::ids::{ModSeq, Uid, UidValidity};
use kisa_mail::session::{
    FetchFields, FetchedMessage, MailboxSearch, StoreOperation, UidSelection,
};

use super::Session;
use super::mailboxes::Access;
use crate::command::{Command, Unwritable, is_atom, to_flag};
use crate::failure::{Failure, Refusal};
use crate::fetch::{Fetch, Rows};
use crate::limits;
use crate::mailbox_name::NameEncoding;
use crate::response::Response;
use crate::uid_set::UidSet;
use crate::wire::{Unreadable, number, tokens};

const DELETED: &str = "\\Deleted";

impl Session {
    pub(super) async fn copy_messages(
        &mut self,
        path: &str,
        uid_validity: UidValidity,
        uids: &[Uid],
        destination: &str,
    ) -> Result<(), Failure> {
        let Some(uids) = UidSet::of(uids) else {
            return Ok(());
        };

        self.open(path, Access::Write, Some(uid_validity)).await?;
        self.copy_set(&uids, destination).await?;
        Ok(())
    }

    /// Copies messages of the open mailbox. Returns the ones the server says it copied, or all
    /// of them when it does not say.
    async fn copy_set(&mut self, uids: &UidSet, destination: &str) -> Result<UidSet, Failure> {
        let command = self.transfer("UID COPY", uids, destination)?;
        let mut copied = None;

        self.connection()?
            .run_with(command, &mut |response| {
                if let Response::Tagged { reply, .. } = response
                    && let Some(code) = reply.code.filter(|code| code.is("COPYUID"))
                {
                    // `COPYUID uidvalidity source destination` (RFC 4315).
                    let mut values = code.values.split(|&byte| byte == b' ');
                    copied = values.nth(1).and_then(UidSet::parse);
                }
                Ok(())
            })
            .await?;

        Ok(copied.unwrap_or_else(|| uids.clone()))
    }

    fn transfer(
        &mut self,
        name: &'static str,
        uids: &UidSet,
        destination: &str,
    ) -> Result<Command<'static>, Failure> {
        let destination = self.namespace.resolve(destination).into_owned();
        let encoded = self.connection()?.names.encode(&destination).into_owned();

        Ok(Command::new(name)
            .word(&uids.to_string())
            .string(&encoded)?)
    }

    /// Moves messages. Without `MOVE` that is a copy and then the removal of exactly the
    /// originals the server says it copied; a refused copy leaves the source alone.
    pub(super) async fn move_to(
        &mut self,
        path: &str,
        uid_validity: UidValidity,
        uids: &[Uid],
        destination: &str,
    ) -> Result<(), Failure> {
        let Some(set) = UidSet::of(uids) else {
            return Ok(());
        };

        self.open(path, Access::Write, Some(uid_validity)).await?;

        if self.connection.has("MOVE") {
            let command = self.transfer("UID MOVE", &set, destination)?;
            return self.connection()?.run(command).await;
        }

        let copied = self.copy_set(&set, destination).await?;
        let copied: Vec<Uid> = uids
            .iter()
            .copied()
            .filter(|&uid| copied.contains(uid))
            .collect();

        match UidSet::of(&copied) {
            Some(copied) => self.expunge_exactly(&copied).await,
            None => Ok(()),
        }
    }

    pub(super) async fn expunge_messages(
        &mut self,
        path: &str,
        uid_validity: UidValidity,
        uids: &[Uid],
    ) -> Result<(), Failure> {
        let Some(uids) = UidSet::of(uids) else {
            return Ok(());
        };

        self.open(path, Access::Write, Some(uid_validity)).await?;
        self.expunge_exactly(&uids).await
    }

    /// Removes exactly `uids` from the open mailbox. With `UIDPLUS` that is `UID EXPUNGE`.
    /// Without it a plain `EXPUNGE` removes every `\Deleted` message, also ones another program
    /// marked and kept (Thunderbird's "mark as deleted"), so those are unmarked for that moment
    /// and marked again after.
    async fn expunge_exactly(&mut self, uids: &UidSet) -> Result<(), Failure> {
        if self.connection.has("UIDPLUS") {
            self.mark(uids, StoreOperation::Add, DELETED).await?;
            let command = Command::new("UID EXPUNGE").word(&uids.to_string());
            return self.connection()?.run(command).await;
        }

        // Without knowing what else would go, nothing is expunged.
        let command = Command::new("UID SEARCH").word(&format!("DELETED NOT UID {uids}"));
        let kept = UidSet::of(&self.run_search(command).await?);

        if let Some(kept) = &kept {
            // Still marked, they would go with the expunge: a refusal here ends it.
            self.mark(kept, StoreOperation::Remove, DELETED).await?;
        }

        let expunged = match self.mark(uids, StoreOperation::Add, DELETED).await {
            Ok(()) => self.connection.run(Command::new("EXPUNGE")).await,
            refused => refused,
        };

        if let Some(kept) = &kept {
            match self.mark(kept, StoreOperation::Add, DELETED).await {
                Err(Failure::Refused(_)) => {
                    tracing::warn!("could not mark other programs' deleted mail again");
                }
                marked => marked?,
            }
        }

        expunged
    }

    async fn mark(
        &mut self,
        uids: &UidSet,
        operation: StoreOperation,
        flag: &str,
    ) -> Result<(), Failure> {
        let command = Command::new("UID STORE")
            .word(&uids.to_string())
            .word(match operation {
                StoreOperation::Add => "+FLAGS.SILENT",
                StoreOperation::Remove => "-FLAGS.SILENT",
            })
            .word(&format!("({flag})"));

        self.connection()?.run(command).await
    }

    pub(super) async fn store_flags(
        &mut self,
        path: &str,
        uid_validity: UidValidity,
        uids: &[Uid],
        operation: StoreOperation,
        flags: &[String],
    ) -> Result<(), Failure> {
        let Some(uids) = UidSet::of(uids) else {
            return Ok(());
        };

        self.open(path, Access::Write, Some(uid_validity)).await?;

        let permanent = self
            .connection
            .selected
            .as_ref()
            .and_then(|open| open.permanent_flags.as_deref());
        // A flag the mailbox does not keep would be gone with this connection.
        let is_kept = |flag: &String| {
            operation == StoreOperation::Remove
                || permanent.is_none_or(|kept| {
                    kept.iter()
                        .any(|known| known == "\\*" || known.eq_ignore_ascii_case(flag))
                })
        };
        let flags: Vec<String> = flags
            .iter()
            .filter_map(|flag| to_flag(flag))
            .filter(is_kept)
            .collect();

        if flags.is_empty() {
            return Err(Failure::Refused(Refusal::No));
        }

        self.mark(&uids, operation, &flags.join(" ")).await
    }

    pub(super) async fn store_labels(
        &mut self,
        path: &str,
        uid_validity: UidValidity,
        uids: &[Uid],
        operation: StoreOperation,
        labels: &[String],
    ) -> Result<(), Failure> {
        let Some(uids) = UidSet::of(uids).filter(|_| !labels.is_empty()) else {
            return Ok(());
        };

        self.open(path, Access::Write, Some(uid_validity)).await?;

        if !self.connection.has("X-GM-EXT-1") {
            return Err(Failure::Refused(Refusal::Bad));
        }

        let names = self.connection.names;
        let command = Command::new("UID STORE")
            .word(&uids.to_string())
            .word(match operation {
                StoreOperation::Add => "+X-GM-LABELS",
                StoreOperation::Remove => "-X-GM-LABELS",
            })
            .list(labels, |command, label| {
                // `\Inbox` is one of Gmail's own labels, `"\\Inbox"` one the user made.
                match label.strip_prefix('\\') {
                    Some(name) if is_atom(name) => Ok(command.word(label)),
                    _ => command.string(&names.encode(label)),
                }
            })?;

        self.connection()?.run(command).await
    }

    pub(super) async fn fetch_messages(
        &mut self,
        path: &str,
        uid_validity: UidValidity,
        selection: &UidSelection,
        fields: &FetchFields,
        changed_since: Option<ModSeq>,
    ) -> Result<Vec<FetchedMessage>, Failure> {
        let Some(uids) = UidSet::select(selection) else {
            return Ok(Vec::new());
        };

        self.open(path, Access::Read, Some(uid_validity)).await?;
        self.run_fetch(&uids, fields, changed_since, None).await
    }

    pub(super) async fn fetch_one_section(
        &mut self,
        path: &str,
        uid_validity: UidValidity,
        uid: Uid,
        section: &str,
        max_bytes: u64,
    ) -> Result<Option<Vec<u8>>, Failure> {
        let Some(uids) = UidSet::of(&[uid]) else {
            return Ok(None);
        };
        let fields = FetchFields {
            sections: vec![section.to_owned()],
            ..FetchFields::default()
        };

        self.open(path, Access::Read, Some(uid_validity)).await?;
        let messages = self
            .run_fetch(&uids, &fields, None, Some(max_bytes))
            .await?;

        Ok(messages
            .into_iter()
            .next()
            .and_then(|message| message.sections?.remove(section)))
    }

    async fn run_fetch(
        &mut self,
        uids: &UidSet,
        fields: &FetchFields,
        changed_since: Option<ModSeq>,
        max_bytes: Option<u64>,
    ) -> Result<Vec<FetchedMessage>, Failure> {
        let connection = self.connection()?;
        let has_no_modseq = connection
            .selected
            .as_ref()
            .is_some_and(|open| open.has_no_modseq);
        let fetch = Fetch {
            uids,
            fields,
            changed_since,
            has_modseq: connection.has_condstore && !has_no_modseq,
            has_gmail: connection.has("X-GM-EXT-1"),
            max_bytes,
            names: connection.names,
        };
        let mut rows = Rows::new(&fetch);

        let fetched = connection
            .run_with(fetch.command()?, &mut |response| match response {
                Response::Fetch(values) => rows.add(values),
                _ => Ok(()),
            })
            .await;

        match fetched {
            // Exchange answers for the messages that are still there and then says this.
            Ok(()) | Err(Failure::Refused(Refusal::SomeGone)) => rows.finish(),
            Err(failure) => Err(failure),
        }
    }

    /// The matching messages, in order. Without a `uid_validity` the mailbox may be under any.
    pub(super) async fn search_messages(
        &mut self,
        path: &str,
        uid_validity: Option<UidValidity>,
        search: &MailboxSearch,
    ) -> Result<Vec<Uid>, Failure> {
        self.open(path, Access::Read, uid_validity).await?;

        let connection = self.connection()?;
        let is_gmail = matches!(
            search,
            MailboxSearch::GmailMessage { .. }
                | MailboxSearch::GmailRaw { .. }
                | MailboxSearch::GmailThread { .. }
        );

        if is_gmail && !connection.has("X-GM-EXT-1") {
            return Err(Failure::Refused(Refusal::Bad));
        }

        let command = to_search(search, connection.names)?;
        self.run_search(command).await
    }

    async fn run_search(&mut self, command: Command<'_>) -> Result<Vec<Uid>, Failure> {
        let mut found: Vec<Uid> = Vec::new();

        self.connection()?
            .run_with(command, &mut |response| {
                let Response::Data { name, values } = response else {
                    return Ok(());
                };
                let room = limits::SEARCH_RESULTS - found.len();

                if name.eq_ignore_ascii_case(b"SEARCH") {
                    read_search(values, room, &mut found)?;
                } else if name.eq_ignore_ascii_case(b"ESEARCH") {
                    found.extend(read_extended_search(values, room)?);
                }
                Ok(())
            })
            .await?;

        found.sort_unstable();
        found.dedup();
        Ok(found)
    }
}

fn to_search(search: &MailboxSearch, names: NameEncoding) -> Result<Command<'static>, Unwritable> {
    let command = Command::new("UID SEARCH");
    // Once `UTF8=ACCEPT` is enabled every search is in UTF-8, and naming a charset is an error
    // (RFC 6855, section 3).
    let in_charset = |command: Command<'static>, text: &str| {
        if text.is_ascii() || names == NameEncoding::Utf8 {
            command
        } else {
            command.word("CHARSET UTF-8")
        }
    };
    let id = |id: &str| -> Result<(), Unwritable> {
        number::<u64>(id.as_bytes()).map(|_| ()).ok_or(Unwritable)
    };

    match search {
        MailboxSearch::All => Ok(command.word("ALL")),
        MailboxSearch::GmailMessage { message_id } => {
            id(message_id)?;
            Ok(command.word("X-GM-MSGID").word(message_id))
        }
        MailboxSearch::GmailThread { thread_id } => {
            id(thread_id)?;
            Ok(command.word("X-GM-THRID").word(thread_id))
        }
        MailboxSearch::GmailRaw { query } => {
            in_charset(command, query).word("X-GM-RAW").string(query)
        }
        MailboxSearch::Header { name, value } => in_charset(command, value)
            .word("HEADER")
            .string(name)?
            .string(value),
        MailboxSearch::Text { text } => in_charset(command, text).word("TEXT").string(text),
        MailboxSearch::UidRange { from, to } => {
            Ok(command.word(&format!("UID {}:{}", (*from).max(1), (*to).max(1))))
        }
    }
}

/// Reads `5 7 9 (MODSEQ 12)`.
fn read_search(values: &[u8], room: usize, found: &mut Vec<Uid>) -> Result<(), Unreadable> {
    let numbers = values
        .split(|&byte| byte == b'(')
        .next()
        .unwrap_or_default();
    let numbers = numbers
        .split(|&byte| byte == b' ')
        .filter(|word| !word.is_empty());

    for (index, word) in numbers.enumerate() {
        let uid: Uid = number(word).filter(|&uid| uid > 0).ok_or(Unreadable)?;
        if index >= room {
            return Err(Unreadable);
        }
        found.push(uid);
    }

    Ok(())
}

/// Reads `(TAG "K5") UID ALL 5:7,9` (RFC 4731). Nothing found has no `ALL`.
fn read_extended_search(values: &[u8], room: usize) -> Result<Vec<Uid>, Unreadable> {
    let values = tokens(values)?;
    let set = values
        .iter()
        .position(|token| token.is_atom("ALL"))
        .and_then(|at| values.get(at + 1));

    match set {
        Some(set) => set
            .bytes()
            .and_then(UidSet::parse)
            .and_then(|set| set.uids(room))
            .ok_or(Unreadable),
        None => Ok(Vec::new()),
    }
}
