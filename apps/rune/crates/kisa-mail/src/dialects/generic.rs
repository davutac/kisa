//! Every other server: folders are labels, and ids are derived from the messages.

use sha2::{Digest, Sha256};

use crate::dialects::MessageIdentity;
use crate::headers::{header_value, parse_header_block, parse_message_ids};
use crate::ids::{LabelId, MailboxRole, MessageId, SystemLabel, ThreadId, user_label_id};
use crate::session::{FetchFields, FetchedMessage, HeaderFields, ImapMailbox, MessageEnvelope};
use crate::store::UserLabel;

/// Bytes of the hash an id keeps, written as twice as many hexadecimal digits.
const ID_BYTES: usize = 16;

pub(super) fn identify(message: &FetchedMessage) -> Option<MessageIdentity> {
    let envelope = message.envelope.as_ref()?;
    let message_id = message_id(message, envelope);

    Some(MessageIdentity {
        thread_id: thread_id(message, envelope, &message_id),
        message_id: MessageId::new(message_id).ok()?,
    })
}

/// Generic servers have no stable message id, so one is derived from the `Message-ID` header. A
/// message without one hashes the fields a copy keeps wherever it is moved, so every copy hashes
/// the same way.
///
/// Cached mail is keyed by these ids, so they can never change: `tests/fixtures/` pins them to
/// what the TypeScript app gives.
fn message_id(message: &FetchedMessage, envelope: &MessageEnvelope) -> String {
    if let Some(id) = first_id(envelope.message_id.as_deref()) {
        return hash_id("id", id);
    }

    let number = |value: Option<String>| value.unwrap_or_default();
    let sender = envelope
        .from
        .first()
        .and_then(|sender| sender.address.as_deref())
        .unwrap_or_default()
        .to_lowercase();

    hash_id(
        "fallback",
        &[
            number(envelope.date.map(|date| date.to_string())).as_str(),
            &sender,
            envelope.subject.as_deref().unwrap_or_default(),
            &number(message.size.map(|size| size.to_string())),
        ]
        .join("\0"),
    )
}

/// The first `References` entry names the conversation's root, so a reply and its original reach
/// the same thread id in whichever order they arrive.
fn thread_id(message: &FetchedMessage, envelope: &MessageEnvelope, message_id: &str) -> ThreadId {
    let headers = message
        .headers
        .as_deref()
        .map(|block| parse_header_block(block).headers)
        .unwrap_or_default();
    let anchor = first_id(header_value(&headers, "references"))
        .or_else(|| first_id(envelope.in_reply_to.as_deref()))
        .or_else(|| first_id(envelope.message_id.as_deref()));
    let id = anchor.map_or_else(|| message_id.to_owned(), |anchor| hash_id("id", anchor));

    ThreadId::new(id).expect("a hashed id is not empty")
}

fn first_id(value: Option<&str>) -> Option<&str> {
    parse_message_ids(value).into_iter().next()
}

fn hash_id(kind: &str, value: &str) -> String {
    let hash = Sha256::new()
        .chain_update(kind)
        .chain_update([0])
        .chain_update(value)
        .finalize();

    hash.iter()
        .take(ID_BYTES)
        .fold(String::from("h:"), |id, byte| id + &format!("{byte:02x}"))
}

/// The label of the folder the copy is in. Archive, and any other role without a label of its
/// own, gives none.
pub(super) fn folder_label(mailbox: &ImapMailbox) -> Option<LabelId> {
    match mailbox.role {
        MailboxRole::Drafts => Some(SystemLabel::Draft.into()),
        MailboxRole::Inbox => Some(SystemLabel::Inbox.into()),
        MailboxRole::Junk => Some(SystemLabel::Spam.into()),
        MailboxRole::Sent => Some(SystemLabel::Sent.into()),
        MailboxRole::Trash => Some(SystemLabel::Trash.into()),
        MailboxRole::None => Some(user_label_id(&label_name(mailbox))),
        MailboxRole::All | MailboxRole::Archive | MailboxRole::Flagged | MailboxRole::Important => {
            None
        }
    }
}

/// The folder's path with `/` between its levels, whatever the server puts there.
fn label_name(mailbox: &ImapMailbox) -> String {
    if mailbox.delimiter.is_empty() {
        mailbox.path.clone()
    } else {
        mailbox.path.replace(&mailbox.delimiter, "/")
    }
}

pub(super) fn skeleton_fields() -> FetchFields {
    FetchFields {
        envelope: true,
        flags: true,
        headers: HeaderFields::Named(vec!["references".into()]),
        internal_date: true,
        size: true,
        ..FetchFields::default()
    }
}

/// Mailboxes a server marks `\All` or `\Flagged`. RFC 6154 expects both to be views of mail that
/// lives in other mailboxes, so the generic dialect does not read them: what such a view shows is
/// no second copy, and counting it as one would let a label's removal delete the only copy there
/// is. The marks come from the server alone, never from a folder's name.
pub(super) fn is_view(role: MailboxRole) -> bool {
    matches!(role, MailboxRole::All | MailboxRole::Flagged)
}

pub(super) fn user_labels(mailboxes: &[ImapMailbox]) -> Vec<UserLabel> {
    mailboxes
        .iter()
        .filter(|mailbox| mailbox.role == MailboxRole::None && mailbox.selectable)
        .map(|mailbox| {
            let name = label_name(mailbox);

            UserLabel {
                id: user_label_id(&name),
                name,
                path: mailbox.path.clone(),
            }
        })
        .collect()
}
