//! Messages and the copies a server keeps of them, and what the lists show of both.
//!
//! As in the engine, a message's labels come from its copies and a conversation's from the
//! messages it is listed by, so the fake files mail by the same rules (`kisa_mail::listing`).

use std::cmp::Ordering;
use std::sync::Arc;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use kisa_contracts::{
    AccountId, AttachmentId, AttachmentSummary, ContentId, EpochMs, LabelId, MailThread,
    MessageBody, MessageId, ThreadKey, ThreadListChange, ThreadMessage, ThreadSummary,
};
use kisa_mail::ids::{SystemLabel, user_label_path};
use kisa_mail::listing::{Labelled, conversation_places, labels_of_copies, listed_messages};
use kisa_shared::attachment::is_outgoing_inline_image;
use kisa_shared::places::{ListingFacts, listing_places};
use kisa_text::collate::locale_compare;
use kisa_text::one_time_code::OneTimeCode;
use kisa_text::preview::to_snippet;
use kisa_text::{body_code, filename, html_text, otp};

use super::FakeWorld;

/// How many changed conversations one event carries.
const MAX_UPSERTS: usize = 200;
const NO_SUBJECT: &str = "(No subject)";

/// One place a server keeps a message. An ordinary server has a copy per folder, so a copy has one
/// folder's label or, in Archive, none. Gmail has one copy that carries every label. Both also
/// carry their flags as labels.
#[derive(Clone)]
pub(crate) struct Copy {
    pub labels: Vec<LabelId>,
    /// Where the copy was before Trash or Spam took it, for Undo.
    pub origin: Option<Vec<LabelId>>,
}

impl Labelled for Copy {
    fn label_ids(&self) -> &[LabelId] {
        &self.labels
    }
}

impl Copy {
    pub fn new(labels: Vec<LabelId>) -> Self {
        Self {
            labels,
            origin: None,
        }
    }

    pub fn is_discarded(&self) -> bool {
        self.is_in(SystemLabel::Spam) || self.is_in(SystemLabel::Trash)
    }

    pub fn set(&mut self, label: &LabelId, applied: bool) {
        self.labels.retain(|other| other != label);

        if applied {
            self.labels.push(label.clone());
        }
    }

    pub fn has(&self, label: &LabelId) -> bool {
        self.labels.contains(label)
    }

    /// The labels that say where the copy is, without its flags.
    pub fn places(&self) -> Vec<LabelId> {
        self.labels
            .iter()
            .filter(|label| !is_flag(label))
            .cloned()
            .collect()
    }

    /// Files the copy elsewhere, keeping its flags.
    pub fn move_to(&mut self, places: impl IntoIterator<Item = LabelId>) {
        self.labels.retain(is_flag);
        self.labels.extend(places);
    }
}

fn is_flag(label: &LabelId) -> bool {
    *label == SystemLabel::Unread || *label == SystemLabel::Starred
}

#[derive(Clone)]
pub(crate) struct Attachment {
    pub bytes: Arc<[u8]>,
    pub content_id: Option<ContentId>,
    pub filename: String,
    pub media_type: String,
    /// The part of the message it is, which is also its id.
    pub section: String,
}

#[derive(Clone)]
pub(crate) struct Person {
    pub address: String,
    pub name: Option<String>,
}

pub(crate) struct Message {
    pub account_id: AccountId,
    pub attachments: Vec<Attachment>,
    pub bcc: Vec<String>,
    pub cc: Vec<String>,
    pub code: Option<OneTimeCode>,
    pub copies: Vec<Copy>,
    pub from: Person,
    pub html: String,
    pub id: MessageId,
    pub sent_at: EpochMs,
    pub subject: String,
    /// The plain rendition search reads.
    pub text: String,
    pub thread_id: kisa_contracts::ThreadId,
    pub to: Vec<String>,
}

/// What a message is made from. The rest follows from it.
pub(crate) struct Letter {
    pub attachments: Vec<Attachment>,
    pub bcc: Vec<String>,
    pub cc: Vec<String>,
    pub copies: Vec<Copy>,
    pub from: Person,
    pub html: String,
    pub id: MessageId,
    /// The value of its `OTP-Token` header.
    pub otp_token: Option<String>,
    pub sent_at: EpochMs,
    pub subject: String,
    pub to: Vec<String>,
}

impl Message {
    pub fn new(key: ThreadKey, letter: Letter) -> Self {
        let text = html_text::to_index_text(&letter.html);
        let is_own = letter
            .copies
            .iter()
            .any(|copy| copy.is_in(SystemLabel::Sent));
        let header = letter
            .otp_token
            .as_deref()
            .and_then(|token| otp::read_otp_token([("OTP-Token", token)]));
        let code = header.or_else(|| {
            let offset = (!is_own)
                .then(|| body_code::find_body_code(&letter.subject, &text, Some(&letter.html)))??;
            body_code::read_body_code(&text, offset)
        });

        Self {
            account_id: key.account_id,
            attachments: letter.attachments,
            bcc: letter.bcc,
            cc: letter.cc,
            code,
            copies: letter.copies,
            from: letter.from,
            html: letter.html,
            id: letter.id,
            sent_at: letter.sent_at,
            subject: letter.subject,
            text,
            thread_id: key.thread_id,
            to: letter.to,
        }
    }

    pub fn is_in_thread(&self, key: &ThreadKey) -> bool {
        self.thread_id == key.thread_id && self.account_id == key.account_id
    }

    pub fn key(&self) -> ThreadKey {
        ThreadKey {
            account_id: self.account_id.clone(),
            thread_id: self.thread_id.clone(),
        }
    }

    fn snippet(&self) -> String {
        to_snippet(&self.text)
    }

    fn attachment_summaries(&self) -> impl Iterator<Item = AttachmentSummary> {
        self.attachments.iter().map(|attachment| AttachmentSummary {
            attachment_id: AttachmentId::new(attachment.section.as_str()).ok(),
            filename: filename::sanitize_attachment_filename(&attachment.filename),
            media_type: attachment.media_type.clone(),
            message_id: self.id.clone(),
            part_id: Some(attachment.section.clone()),
            size: attachment.bytes.len() as u64,
        })
    }

    /// The body with the images that came with it in place of the references to them.
    fn html_with_images(&self) -> String {
        self.attachments
            .iter()
            .filter(|attachment| is_outgoing_inline_image(&attachment.media_type))
            .filter_map(|attachment| Some((attachment.content_id.as_ref()?, attachment)))
            .fold(self.html.clone(), |html, (content_id, attachment)| {
                let bytes = BASE64_STANDARD.encode(&attachment.bytes);
                html.replace(
                    &format!("cid:{content_id}"),
                    &format!("data:{};base64,{bytes}", attachment.media_type),
                )
            })
    }

    fn shown(&self, labels: &[LabelId]) -> ThreadMessage {
        ThreadMessage {
            attachments: self.attachment_summaries().collect(),
            bcc: join_addresses(&self.bcc),
            body: MessageBody {
                html: Some(self.html_with_images()),
                text: None,
            },
            cc: join_addresses(&self.cc),
            from: format_mailbox(&self.from),
            id: self.id.clone(),
            label_ids: without_unread(labels).cloned().collect(),
            reply_to: None,
            sender_authenticated: false,
            sender_brand: None,
            sent_at: self.sent_at,
            snippet: self.snippet(),
            subject: subject_or_none(&self.subject),
            to: join_addresses(&self.to),
        }
    }
}

/// A message with the labels its copies give it.
struct Filed<'a> {
    labels: Vec<LabelId>,
    message: &'a Message,
}

impl Labelled for Filed<'_> {
    fn label_ids(&self) -> &[LabelId] {
        &self.labels
    }
}

/// A conversation as its row and its page read it: the messages it is listed by, oldest first.
pub(crate) struct Conversation<'a> {
    messages: Vec<Filed<'a>>,
    labels: Vec<LabelId>,
    pub is_in_spam: bool,
    pub is_in_trash: bool,
    pub is_in_inbox: bool,
    pub is_in_sent: bool,
}

impl<'a> Conversation<'a> {
    /// `None` without messages. Every one given is of the same conversation.
    pub fn of(messages: impl IntoIterator<Item = &'a Message>) -> Option<Self> {
        let mut filed: Vec<_> = messages
            .into_iter()
            .map(|message| Filed {
                labels: sort_labels(labels_of_copies(&message.copies)),
                message,
            })
            .collect();
        filed.sort_by(|left, right| {
            (left.message.sent_at, &left.message.id)
                .cmp(&(right.message.sent_at, &right.message.id))
        });

        let places = conversation_places(&filed);
        let listed: Vec<_> = listed_messages(&filed)
            .into_iter()
            .map(|filed| filed.message.id.clone())
            .collect();
        filed.retain(|filed| listed.contains(&filed.message.id));

        if filed.is_empty() {
            return None;
        }

        let labels = sort_labels(
            filed
                .iter()
                .flat_map(|filed| filed.labels.iter().cloned())
                .collect(),
        );

        Some(Self {
            messages: filed,
            labels,
            is_in_spam: places.is_in_spam,
            is_in_trash: places.is_in_trash,
            is_in_inbox: places.is_in_inbox,
            is_in_sent: places.is_in_sent,
        })
    }

    pub fn newest(&self) -> &'a Message {
        self.messages
            .last()
            .expect("a conversation has a message")
            .message
    }

    pub fn messages(&self) -> impl DoubleEndedIterator<Item = &'a Message> {
        self.messages.iter().map(|filed| filed.message)
    }

    pub fn is_unread(&self) -> bool {
        self.has(SystemLabel::Unread)
    }

    pub fn has(&self, label: SystemLabel) -> bool {
        self.labels.iter().any(|id| *id == label)
    }

    pub fn labels(&self) -> &[LabelId] {
        &self.labels
    }

    pub fn code(&self) -> Option<&'a OneTimeCode> {
        self.messages()
            .rev()
            .find_map(|message| message.code.as_ref())
    }

    pub fn has_attachments(&self) -> bool {
        self.messages()
            .any(|message| !message.attachments.is_empty())
    }

    pub fn places(&self) -> Vec<String> {
        let user_labels: Vec<_> = self
            .labels
            .iter()
            .filter_map(|label| user_label_path(label.as_str()))
            .map(str::to_owned)
            .collect();

        listing_places(&ListingFacts {
            is_in_inbox: self.is_in_inbox,
            is_in_sent: self.is_in_sent,
            is_in_spam: self.is_in_spam,
            is_in_trash: self.is_in_trash,
            is_starred: self.has(SystemLabel::Starred),
            user_labels: &user_labels,
        })
    }

    pub fn summary(&self) -> ThreadSummary {
        let newest = self.newest();

        ThreadSummary {
            account_id: newest.account_id.clone(),
            attachments: self
                .messages()
                .flat_map(Message::attachment_summaries)
                .collect(),
            from: format_mailbox(&newest.from),
            has_attachments: self.has_attachments(),
            has_one_time_code: self.code().is_some(),
            is_unread: self.is_unread(),
            labels: self.labels.iter().map(label_name).collect(),
            latest_at: newest.sent_at,
            message_count: u32::try_from(self.messages.len()).unwrap_or(u32::MAX),
            places: self.places(),
            snippet: self
                .messages()
                .rev()
                .map(Message::snippet)
                .find(|snippet| !snippet.is_empty())
                .unwrap_or_default(),
            subject: self.subject().to_owned(),
            thread_id: newest.thread_id.clone(),
        }
    }

    fn subject(&self) -> &'a str {
        self.messages()
            .next()
            .map_or("", |message| message.subject.as_str())
    }

    pub fn thread(&self, awaits_server: bool) -> MailThread {
        let newest = self.newest();

        MailThread {
            account_id: newest.account_id.clone(),
            awaits_server,
            labels: without_unread(&self.labels).map(label_name).collect(),
            messages: self
                .messages
                .iter()
                .map(|filed| filed.message.shown(&filed.labels))
                .collect(),
            places: self.places(),
            subject: subject_or_none(self.subject()),
            thread_id: newest.thread_id.clone(),
        }
    }
}

impl FakeWorld {
    pub fn conversation(&self, key: &ThreadKey) -> Option<Conversation<'_>> {
        Conversation::of(
            self.messages
                .iter()
                .filter(|message| message.is_in_thread(key)),
        )
    }

    /// Every conversation of these accounts, in no particular order.
    pub fn conversations(&self, accounts: &[AccountId]) -> Vec<Conversation<'_>> {
        let mut by_thread: Vec<_> = self
            .messages
            .iter()
            .filter(|message| accounts.contains(&message.account_id))
            .collect();
        by_thread.sort_by(|left, right| {
            (&left.account_id, &left.thread_id).cmp(&(&right.account_id, &right.thread_id))
        });

        by_thread
            .chunk_by(|left, right| {
                left.account_id == right.account_id && left.thread_id == right.thread_id
            })
            .filter_map(|thread| Conversation::of(thread.iter().copied()))
            .collect()
    }

    /// Runs a change to conversations and tells the windows, in one event per account, which rows
    /// it changed: the given ones first, then the newest first, then those that are gone. Says
    /// nothing when no row changed.
    pub fn change_mail<R>(
        &mut self,
        account_id: &AccountId,
        acted_on: &[ThreadKey],
        change: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let before = self.summaries_of(account_id);
        let result = change(self);
        let after = self.summaries_of(account_id);

        let mut upserts: Vec<_> = after
            .iter()
            .filter(|summary| !before.contains(summary))
            .cloned()
            .collect();
        let rank = |summary: &ThreadSummary| {
            acted_on
                .iter()
                .position(|key| *key == summary.key())
                .unwrap_or(usize::MAX)
        };
        upserts.sort_by_key(|summary| (rank(summary), std::cmp::Reverse(summary.latest_at)));
        upserts.truncate(MAX_UPSERTS);
        let removed = before
            .iter()
            .map(ThreadSummary::key)
            .filter(|key| !after.iter().any(|summary| summary.key() == *key));

        let changes: Vec<_> = upserts
            .into_iter()
            .map(ThreadListChange::Upsert)
            .chain(removed.map(ThreadListChange::Remove))
            .collect();

        if !changes.is_empty() {
            self.emit(kisa_contracts::KisaEvent::ThreadListUpdated { changes });
        }

        result
    }

    fn summaries_of(&self, account_id: &AccountId) -> Vec<ThreadSummary> {
        self.conversations(std::slice::from_ref(account_id))
            .iter()
            .map(Conversation::summary)
            .collect()
    }
}

/// What the interface calls a label: user labels by path, system ones by id.
pub(crate) fn label_name(label: &LabelId) -> String {
    user_label_path(label.as_str())
        .unwrap_or(label.as_str())
        .to_owned()
}

fn without_unread(labels: &[LabelId]) -> impl Iterator<Item = &LabelId> {
    labels.iter().filter(|label| **label != SystemLabel::Unread)
}

fn subject_or_none(subject: &str) -> String {
    if subject.is_empty() {
        NO_SUBJECT.to_owned()
    } else {
        subject.to_owned()
    }
}

fn join_addresses(addresses: &[String]) -> Option<String> {
    (!addresses.is_empty()).then(|| addresses.join(", "))
}

/// `Name <address>`, quoting a name the address grammar would misread.
pub(crate) fn format_mailbox(person: &Person) -> String {
    let Some(name) = person.name.as_deref().filter(|name| !name.is_empty()) else {
        return person.address.clone();
    };

    if name.contains(['"', ',', ':', ';', '<', '>', '@']) {
        let bare = name.replace(['"', '\\'], "");
        format!("\"{bare}\" <{}>", person.address)
    } else {
        format!("{name} <{}>", person.address)
    }
}

/// System labels in the order the lists show them, then the user's by name.
fn sort_labels(mut labels: Vec<LabelId>) -> Vec<LabelId> {
    const ORDER: [SystemLabel; 8] = [
        SystemLabel::Inbox,
        SystemLabel::Unread,
        SystemLabel::Starred,
        SystemLabel::Important,
        SystemLabel::Sent,
        SystemLabel::Draft,
        SystemLabel::Spam,
        SystemLabel::Trash,
    ];
    let rank = |label: &LabelId| ORDER.iter().position(|system| *label == *system);

    labels.sort_by(|left, right| match (rank(left), rank(right)) {
        (Some(left), Some(right)) => left.cmp(&right),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => locale_compare(left.as_str(), right.as_str()).then_with(|| left.cmp(right)),
    });
    labels.dedup();
    labels
}
