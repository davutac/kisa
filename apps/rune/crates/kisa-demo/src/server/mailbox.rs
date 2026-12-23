//! A mailbox and the messages in it.

use std::collections::BTreeMap;

use kisa_mail::headers::parse_message_ids;
use kisa_mail::ids::{ModSeq, Uid, UidValidity};
use kisa_mail::session::{
    FetchFields, FetchedMessage, ImapMailbox, MailboxSearch, StoreOperation, UidSelection,
};

use super::Message;

pub(super) const INBOX_LABEL: &str = "\\Inbox";

/// What Gmail keeps with a message, whichever mailbox holds it.
#[derive(Clone)]
pub(super) struct GmailIdentity {
    pub(super) labels: Vec<String>,
    pub(super) message_id: String,
    pub(super) thread_id: String,
}

#[derive(Clone)]
pub(super) struct Stored {
    pub(super) flags: Vec<String>,
    pub(super) gmail: Option<GmailIdentity>,
    pub(super) internal_date: i64,
    pub(super) message: Message,
    pub(super) modseq: ModSeq,
}

pub(super) struct Mailbox {
    pub(super) highest_modseq: ModSeq,
    pub(super) info: ImapMailbox,
    pub(super) messages: BTreeMap<Uid, Stored>,
    pub(super) uid_next: Uid,
    pub(super) uid_validity: UidValidity,
}

impl Mailbox {
    /// In ascending UID order.
    pub(super) fn fetch(
        &self,
        selection: &UidSelection,
        fields: &FetchFields,
        changed_since: Option<ModSeq>,
        has_condstore: bool,
    ) -> Vec<FetchedMessage> {
        self.messages
            .iter()
            .filter(|(uid, held)| {
                is_selected(selection, **uid)
                    && changed_since.is_none_or(|since| held.modseq > since)
                    && (fields.sections.is_empty() || !held.message.withholds_sections)
            })
            .map(|(uid, held)| held.fetched(*uid, fields, has_condstore))
            .collect()
    }

    pub(super) fn search(&self, search: &MailboxSearch) -> Vec<Uid> {
        self.messages
            .iter()
            .filter(|(uid, held)| held.matches(**uid, search))
            .map(|(uid, _)| *uid)
            .collect()
    }

    pub(super) fn section(&self, uid: Uid, section: &str) -> Option<&Vec<u8>> {
        self.messages.get(&uid)?.message.sections.get(section)
    }

    pub(super) fn holds(&self, uid: Uid) -> bool {
        self.messages.contains_key(&uid)
    }

    pub(super) fn skip_uids(&mut self, by: u32) {
        self.uid_next += by;
    }

    pub(super) fn set_flags_unreported(&mut self, uid: Uid, flags: Vec<String>) {
        if let Some(stored) = self.messages.get_mut(&uid) {
            stored.flags = flags;
        }
    }
}

impl Stored {
    pub(super) fn is_in_gmail_inbox(&self) -> bool {
        self.gmail
            .as_ref()
            .is_some_and(|gmail| gmail.labels.iter().any(|label| label == INBOX_LABEL))
    }

    fn fetched(&self, uid: Uid, fields: &FetchFields, has_condstore: bool) -> FetchedMessage {
        let message = &self.message;
        let gmail = self.gmail.as_ref().filter(|_| fields.gmail);

        FetchedMessage {
            envelope: fields.envelope.then(|| message.envelope.clone()),
            flags: if fields.flags {
                self.flags.clone()
            } else {
                Vec::new()
            },
            gmail_labels: gmail.map(|gmail| gmail.labels.clone()),
            gmail_message_id: gmail.map(|gmail| gmail.message_id.clone()),
            gmail_thread_id: gmail.map(|gmail| gmail.thread_id.clone()),
            headers: message.header_block(&fields.headers),
            internal_date: fields.internal_date.then_some(self.internal_date),
            modseq: has_condstore.then_some(self.modseq),
            sections: (!fields.sections.is_empty()).then(|| {
                fields
                    .sections
                    .iter()
                    .filter_map(|section| {
                        Some((section.clone(), message.sections.get(section)?.clone()))
                    })
                    .collect()
            }),
            size: fields.size.then_some(message.size),
            structure: message.structure.clone().filter(|_| fields.structure),
            uid,
        }
    }

    fn matches(&self, uid: Uid, search: &MailboxSearch) -> bool {
        let gmail = self.gmail.as_ref();

        match search {
            MailboxSearch::All => true,
            MailboxSearch::UidRange { from, to } => (from..=to).contains(&&uid),
            MailboxSearch::Header { name, value } => self.message.has_header(name, value),
            MailboxSearch::GmailMessage { message_id } => {
                gmail.is_some_and(|gmail| gmail.message_id == *message_id)
            }
            MailboxSearch::GmailThread { thread_id } => {
                gmail.is_some_and(|gmail| gmail.thread_id == *thread_id)
            }
            // Only the `rfc822msgid:` operator, which is all the engine sends.
            MailboxSearch::GmailRaw { query } => {
                gmail.is_some()
                    && query
                        .strip_prefix("rfc822msgid:")
                        .and_then(|id| parse_message_ids(Some(id)).first().copied())
                        .is_some_and(|id| without_brackets(&self.message) == Some(id))
            }
            // Text search is not offered.
            MailboxSearch::Text { .. } => false,
        }
    }
}

pub(super) fn without_brackets(message: &Message) -> Option<&str> {
    parse_message_ids(message.envelope.message_id.as_deref())
        .first()
        .copied()
}

fn is_selected(selection: &UidSelection, uid: Uid) -> bool {
    match selection {
        UidSelection::Range { from, to } => uid >= *from && to.is_none_or(|to| uid <= to),
        UidSelection::Uids(uids) => uids.contains(&uid),
    }
}

/// Adds or removes flags or labels, each once.
pub(super) fn apply(held: &mut Vec<String>, operation: StoreOperation, items: &[String]) {
    match operation {
        StoreOperation::Add => {
            for item in items {
                if !held.contains(item) {
                    held.push(item.clone());
                }
            }
        }
        StoreOperation::Remove => held.retain(|item| !items.contains(item)),
    }
}
