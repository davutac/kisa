//! Conversations, labels, drafts, sending, search and index progress.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::ids::{
    AccountId, AttachmentCapability, AttachmentId, ContentId, DraftId, EpochMs, LabelId, MessageId,
    ReferenceId, ThreadId,
};
use crate::signature::SignatureSnapshot;
use crate::validation::{
    InvalidRequest, Validity, at_most, is_hex_color, none_empty, not_empty, require,
};

/// The largest selection one bulk action accepts.
pub const MAX_BULK_THREADS: usize = 5000;
pub const MAX_OUTGOING_ATTACHMENT_BYTES: u64 = 25_000_000;
pub const MAX_OUTGOING_ATTACHMENT_COUNT: usize = 100;
/// Gmail's documented maximum for the Subject header value.
pub const MAX_SUBJECT_LENGTH: usize = 998;

/// A conversation, wherever it is named. Two accounts can hold the same thread id.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ThreadKey {
    pub account_id: AccountId,
    pub thread_id: ThreadId,
}

// ---------------------------------------------------------------- Attachments

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct AttachmentSummary {
    pub attachment_id: Option<AttachmentId>,
    pub filename: String,
    pub media_type: String,
    pub message_id: MessageId,
    pub part_id: Option<String>,
    pub size: u64,
}

redacted_debug!(AttachmentSummary {
    attachment_id,
    media_type,
    message_id,
    size
});

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AttachmentRequest {
    pub account_id: AccountId,
    pub attachment_id: AttachmentId,
    pub message_id: MessageId,
    pub part_id: Option<String>,
}

/// How a save dialog ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveOutcome {
    Cancelled,
    Saved,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewKind {
    Image,
    Pdf,
}

#[derive(Clone, PartialEq, Eq)]
pub struct AttachmentPreview {
    pub bytes: Arc<[u8]>,
    pub filename: String,
    pub kind: PreviewKind,
    pub media_type: String,
}

redacted_debug!(AttachmentPreview { kind, media_type });

/// An image to draw, with the type its bytes were found to be.
#[derive(Clone, PartialEq, Eq)]
pub struct ImageBytes {
    pub bytes: Arc<[u8]>,
    pub media_type: String,
}

redacted_debug!(ImageBytes { media_type });

/// A file the user handed to Kisa. Holding one is what allows Kisa to read and send that path, so
/// it must never be made from a path found in a message, a draft or any other text.
#[derive(Clone, PartialEq, Eq)]
pub struct UserFile {
    path: PathBuf,
    media_type: String,
}

redacted_debug!(UserFile { media_type });

impl UserFile {
    /// Call this only where the operating system reports that the user picked the file in a
    /// dialog, dropped it on a window or pasted it. `media_type` may be empty when unknown.
    pub fn from_a_file_the_user_picked_dropped_or_pasted(
        path: PathBuf,
        media_type: impl Into<String>,
    ) -> Result<Self, InvalidRequest> {
        require(!path.as_os_str().is_empty())?;
        Ok(Self {
            path,
            media_type: media_type.into(),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn media_type(&self) -> &str {
        &self.media_type
    }
}

/// Asks for the right to send an attachment the window has authorized.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrepareAttachment {
    /// Set for an inline image, which the message body refers to by this id.
    pub content_id: Option<ContentId>,
    pub reference_id: ReferenceId,
}

/// The limit on files authorized, prepared or attached at once.
pub fn validate_attachment_count(count: usize) -> Validity {
    require(count <= MAX_OUTGOING_ATTACHMENT_COUNT)
}

// ---------------------------------------------------------------- Conversations

/// A conversation as a list row.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct ThreadSummary {
    pub account_id: AccountId,
    pub attachments: Vec<AttachmentSummary>,
    pub from: String,
    pub has_attachments: bool,
    pub has_one_time_code: bool,
    pub is_unread: bool,
    /// The names of its labels, not their ids.
    pub labels: Vec<String>,
    pub latest_at: EpochMs,
    pub message_count: u32,
    /// The places that list the conversation, by key. The engine decides them; the UI never
    /// works them out from `labels`.
    pub places: Vec<String>,
    pub snippet: String,
    pub subject: String,
    pub thread_id: ThreadId,
}

redacted_debug!(ThreadSummary {
    account_id,
    thread_id,
    is_unread,
    latest_at,
    message_count,
    places,
});

impl ThreadSummary {
    pub fn key(&self) -> ThreadKey {
        ThreadKey {
            account_id: self.account_id.clone(),
            thread_id: self.thread_id.clone(),
        }
    }
}

/// A received message's body. The HTML is hostile input: nothing in it may load, run or link
/// without passing the checks for message content.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct MessageBody {
    pub html: Option<String>,
    pub text: Option<String>,
}

redacted_debug!(MessageBody {});

/// A sender's logo from its domain's BIMI record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SenderBrand {
    pub domain: String,
    pub image_data_url: String,
}

#[derive(Clone, PartialEq, Eq)]
pub struct ThreadMessage {
    pub attachments: Vec<AttachmentSummary>,
    pub bcc: Option<String>,
    pub body: MessageBody,
    pub cc: Option<String>,
    pub from: String,
    pub id: MessageId,
    pub label_ids: Vec<LabelId>,
    pub reply_to: Option<String>,
    /// Whether Gmail authenticated the domain of `from`.
    pub sender_authenticated: bool,
    pub sender_brand: Option<SenderBrand>,
    pub sent_at: EpochMs,
    pub snippet: String,
    pub subject: String,
    pub to: Option<String>,
}

redacted_debug!(ThreadMessage {
    id,
    label_ids,
    sender_authenticated,
    sent_at
});

#[derive(Clone, PartialEq, Eq)]
pub struct MailThread {
    pub account_id: AccountId,
    /// Read from the cache alone, with work left for the server: inline images to fetch, or the
    /// conversation to mark read. Loading it in full does that.
    pub awaits_server: bool,
    /// The names of its labels, not their ids.
    pub labels: Vec<String>,
    pub messages: Vec<ThreadMessage>,
    /// See [`ThreadSummary::places`].
    pub places: Vec<String>,
    pub subject: String,
    pub thread_id: ThreadId,
}

redacted_debug!(MailThread {
    account_id,
    thread_id,
    awaits_server,
    messages,
    places
});

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadLoadRequest {
    pub key: ThreadKey,
    /// Answers from the cache, downloading only bodies it lacks, so the conversation shows before
    /// inline images arrive or it is marked read.
    pub cached_only: bool,
}

/// One step of an ordered list update.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThreadListChange {
    Upsert(ThreadSummary),
    Remove(ThreadKey),
}

// ---------------------------------------------------------------- Labels

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LabelColor {
    /// `#rrggbb`
    pub background: String,
    /// Derived from the background: black or white, whichever reads better.
    pub text: String,
}

/// A label background as `#rrggbb` in lower case. The text colour is derived from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabelBackground(String);

impl LabelBackground {
    pub fn new(color: impl Into<String>) -> Result<Self, InvalidRequest> {
        let color = color.into();
        require(is_hex_color(&color, false))?;
        Ok(Self(color))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

named_enum! {
    pub enum LabelKind {
        /// Built in, such as Inbox.
        System = "system",
        User = "user",
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label {
    pub color: Option<LabelColor>,
    pub id: LabelId,
    pub kind: LabelKind,
    /// For a user label its full `/`-separated path.
    pub name: String,
    pub thread_count: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LabelCatalog {
    pub labels: Vec<Label>,
    pub synced_at: Option<EpochMs>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewLabel {
    pub account_id: AccountId,
    /// `None` lets the service pick one.
    pub color: Option<LabelBackground>,
    pub name: String,
}

impl NewLabel {
    pub fn validate(&self) -> Validity {
        not_empty(&self.name)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabelUpdate {
    pub account_id: AccountId,
    /// `None` keeps the colour it has.
    pub color: Option<LabelBackground>,
    pub label_id: LabelId,
    pub name: String,
}

impl LabelUpdate {
    pub fn validate(&self) -> Validity {
        not_empty(&self.name)
    }
}

// ---------------------------------------------------------------- Bulk actions

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BulkOperation {
    /// `is_unread` is the state to move to.
    SetReadState {
        is_unread: bool,
    },
    SetLabel {
        applied: bool,
        label_id: LabelId,
    },
    Trash,
    MoveToInbox,
    MoveToSpam,
    DeleteForever,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BulkRequest {
    pub operation: BulkOperation,
    /// 1 to [`MAX_BULK_THREADS`].
    pub threads: Vec<ThreadKey>,
}

impl BulkRequest {
    pub fn validate(&self) -> Validity {
        require((1..=MAX_BULK_THREADS).contains(&self.threads.len()))
    }
}

/// Every requested thread is in exactly one of the two lists.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BulkResult {
    pub failed: Vec<ThreadKey>,
    pub succeeded: Vec<ThreadKey>,
}

// ---------------------------------------------------------------- Drafts and sending

/// A body the user composed, in both forms it is sent in.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HtmlAndText {
    pub html: String,
    pub text: String,
}

redacted_debug!(HtmlAndText {});

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReplyAction {
    Forward,
    Reply,
    ReplyAll,
}

impl From<ReplyAction> for DraftKind {
    fn from(action: ReplyAction) -> Self {
        match action {
            ReplyAction::Forward => Self::Forward,
            ReplyAction::Reply => Self::Reply,
            ReplyAction::ReplyAll => Self::ReplyAll,
        }
    }
}

/// A reply to, or forward of, a message in a conversation.
#[derive(Clone, PartialEq, Eq)]
pub struct ThreadReply {
    pub account_id: AccountId,
    pub action: ReplyAction,
    pub attachments: Vec<AttachmentCapability>,
    pub bcc: Vec<String>,
    pub body: HtmlAndText,
    pub cc: Vec<String>,
    /// The saved draft this message comes from. With it, the service holds the message for the
    /// Undo send delay, keeps the draft out of sight meanwhile, and deletes it once the server
    /// has the message.
    pub draft_id: Option<DraftId>,
    pub message_id: MessageId,
    pub signature: Option<SignatureSnapshot>,
    pub thread_id: ThreadId,
    pub to: Vec<String>,
}

redacted_debug!(ThreadReply {
    account_id,
    thread_id,
    message_id,
    draft_id,
    action
});

impl ThreadReply {
    pub fn validate(&self) -> Validity {
        validate_attachment_count(self.attachments.len())?;
        validate_recipients(&self.to, &self.cc, &self.bcc)?;
        validate_snapshot(self.signature.as_ref())
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct NewMessage {
    pub account_id: AccountId,
    pub attachments: Vec<AttachmentCapability>,
    pub bcc: Vec<String>,
    pub body: HtmlAndText,
    pub cc: Vec<String>,
    /// See [`ThreadReply::draft_id`].
    pub draft_id: Option<DraftId>,
    pub signature: Option<SignatureSnapshot>,
    pub subject: String,
    pub to: Vec<String>,
}

redacted_debug!(NewMessage {
    account_id,
    draft_id
});

impl NewMessage {
    pub fn validate(&self) -> Validity {
        validate_attachment_count(self.attachments.len())?;
        validate_recipients(&self.to, &self.cc, &self.bcc)?;
        at_most(&self.subject, MAX_SUBJECT_LENGTH)?;
        validate_snapshot(self.signature.as_ref())
    }
}

/// A send that went out, or one Undo took back while it waited.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SendResult {
    /// The server may have refused some recipients while it took the message for others.
    Sent {
        refused_recipients: Vec<String>,
    },
    Canceled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CancelOutcome {
    /// Undo came in time and the draft is back where it was.
    Canceled,
    /// The message has already gone to the server, or its draft was replaced meanwhile, so it is
    /// sent as it is.
    TooLate,
}

named_enum! {
    pub enum DraftKind {
        Forward = "forward",
        New = "new",
        Reply = "reply",
        ReplyAll = "reply-all",
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct DraftAttachment {
    pub content_id: Option<ContentId>,
    pub filename: String,
    pub id: String,
    pub media_type: String,
    /// Valid only in the window the draft was loaded for or the file was authorized in.
    pub reference_id: ReferenceId,
    pub size: u64,
}

redacted_debug!(DraftAttachment {
    id,
    media_type,
    reference_id,
    size
});

impl DraftAttachment {
    pub fn validate(&self) -> Validity {
        not_empty(&self.filename)?;
        not_empty(&self.id)?;
        not_empty(&self.media_type)
    }
}

/// A composition to save. Its subject has no limit until it is sent.
#[derive(Clone, PartialEq, Eq)]
pub struct DraftInput {
    pub account_id: Option<AccountId>,
    pub attachments: Vec<DraftAttachment>,
    pub bcc: Vec<String>,
    pub body: HtmlAndText,
    pub cc: Vec<String>,
    pub id: DraftId,
    pub kind: DraftKind,
    pub message_id: Option<MessageId>,
    pub signature: Option<SignatureSnapshot>,
    /// Whether the user took the signature out, so it is not put back.
    pub signature_removed: bool,
    pub subject: String,
    pub thread_id: Option<ThreadId>,
    pub to: Vec<String>,
}

redacted_debug!(DraftInput {
    account_id,
    id,
    kind,
    message_id,
    thread_id
});

impl DraftInput {
    pub fn validate(&self) -> Validity {
        validate_attachment_count(self.attachments.len())?;
        self.attachments
            .iter()
            .try_for_each(DraftAttachment::validate)?;
        validate_recipients(&self.to, &self.cc, &self.bcc)?;
        validate_snapshot(self.signature.as_ref())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    pub input: DraftInput,
    pub created_at: EpochMs,
    pub updated_at: EpochMs,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraftDiscard {
    pub account_id: Option<AccountId>,
    pub draft_id: DraftId,
    /// Keeps the attached files Kisa owns, for a draft that lives on elsewhere.
    pub preserve_attachments: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(
    clippy::large_enum_variant,
    reason = "few exist at once, so matching without a box matters more"
)]
pub enum DraftChange {
    Upsert(Draft),
    Remove {
        account_id: Option<AccountId>,
        draft_id: DraftId,
        thread_id: Option<ThreadId>,
    },
}

fn validate_recipients(to: &[String], cc: &[String], bcc: &[String]) -> Validity {
    none_empty(to)?;
    none_empty(cc)?;
    none_empty(bcc)
}

fn validate_snapshot(signature: Option<&SignatureSnapshot>) -> Validity {
    signature.map_or(Ok(()), SignatureSnapshot::validate)
}

/// A sender whose remote images the account has agreed to load.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TrustedImageSender {
    pub account_id: AccountId,
    pub sender_email: String,
}

impl TrustedImageSender {
    pub fn validate(&self) -> Validity {
        not_empty(&self.sender_email)
    }
}

// ---------------------------------------------------------------- Lists and search

named_enum! {
    pub enum Mailbox {
        Inbox = "inbox",
        Sent = "sent",
        Spam = "spam",
        Starred = "starred",
        Trash = "trash",
    }
}

/// What a mailbox list shows.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum MailboxPlace {
    System(Mailbox),
    /// Every conversation carrying this user label outside Spam and Trash. The label's name, its
    /// full `/`-separated path, is matched without regard to ASCII case, so one place spans
    /// accounts.
    Label(String),
}

impl From<Mailbox> for MailboxPlace {
    fn from(mailbox: Mailbox) -> Self {
        Self::System(mailbox)
    }
}

/// The last row of a page. The next page starts after it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadCursor {
    pub account_id: AccountId,
    pub latest_at: EpochMs,
    pub thread_id: ThreadId,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ThreadPageRequest {
    pub account_ids: Vec<AccountId>,
    pub cursor: Option<ThreadCursor>,
    /// `None` is the Inbox.
    pub mailbox: Option<MailboxPlace>,
    pub unread_only: bool,
}

impl ThreadPageRequest {
    pub fn validate(&self) -> Validity {
        match &self.mailbox {
            Some(MailboxPlace::Label(name)) => not_empty(name),
            Some(MailboxPlace::System(_)) | None => Ok(()),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ThreadPage {
    /// `None` on the last page.
    pub next_cursor: Option<ThreadCursor>,
    pub threads: Vec<ThreadSummary>,
}

/// Unread conversations in a scope's Inbox and in its Spam.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UnreadCounts {
    pub inbox: u32,
    pub spam: u32,
}

/// Unread conversations on each account's user label places, and, per account, those carrying any
/// user label, each counted once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UnreadLabels {
    pub accounts: Vec<AccountCount>,
    pub labels: Vec<LabelCount>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountCount {
    pub account_id: AccountId,
    pub count: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabelCount {
    pub account_id: AccountId,
    pub count: u32,
    /// The label's name.
    pub label: String,
}

named_enum! {
    /// The operators search turns into pills, spelled the way Gmail spells them.
    pub enum SearchField {
        After = "after",
        Before = "before",
        From = "from",
        Has = "has",
        Is = "is",
        Label = "label",
        Subject = "subject",
        To = "to",
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct SearchFilter {
    pub field: SearchField,
    pub value: String,
}

redacted_debug!(SearchFilter { field });

#[derive(Clone, Default, PartialEq, Eq)]
pub struct SearchRequest {
    pub account_ids: Vec<AccountId>,
    /// Leaves out what is in Trash. Spam is always left out unless a filter names it.
    pub except_trash: bool,
    pub filters: Vec<SearchFilter>,
    /// `None` leaves the limit to the service.
    pub limit: Option<u32>,
    /// Only messages received before this.
    pub received_before: Option<EpochMs>,
    /// Only messages received at this time or later.
    pub received_from: Option<EpochMs>,
    pub text: Option<String>,
}

redacted_debug!(SearchRequest {
    account_ids,
    filters,
    limit
});

impl SearchRequest {
    /// A day is asked for with `received_from` and `received_before`: only who asks knows in which
    /// time zone it is meant.
    pub fn validate(&self) -> Validity {
        self.filters.iter().try_for_each(|filter| {
            require(!matches!(
                filter.field,
                SearchField::After | SearchField::Before
            ))?;
            not_empty(&filter.value)
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchResults {
    /// More matched than were returned, so the list is a top slice.
    pub has_more: bool,
    pub threads: Vec<ThreadSummary>,
}

/// Which side of a message to draw addresses from, or both for composing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AddressRole {
    Correspondent,
    Recipient,
    Sender,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct SenderSuggestionRequest {
    pub account_ids: Vec<AccountId>,
    pub limit: Option<u32>,
    pub query: Option<String>,
    /// `None` means senders.
    pub role: Option<AddressRole>,
}

redacted_debug!(SenderSuggestionRequest {
    account_ids,
    limit,
    role
});

#[derive(Clone, PartialEq, Eq)]
pub struct SenderSuggestion {
    pub address: String,
    pub message_count: u32,
    pub name: Option<String>,
}

redacted_debug!(SenderSuggestion { message_count });

// ---------------------------------------------------------------- Index progress

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IndexStatus {
    Complete,
    Failed,
    /// The server lists none of the mailboxes the account's mail is read from.
    Hidden,
    Idle,
    Paused,
    Running,
}

/// How far an account's mail has been cached for search.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexProgress {
    pub account_id: AccountId,
    /// Fixed words for the user.
    pub error: Option<String>,
    pub estimated_messages: Option<u64>,
    pub estimated_threads: Option<u64>,
    pub indexed_messages: u64,
    pub indexed_threads: u64,
    /// The oldest message indexed so far.
    pub oldest_indexed_at: Option<EpochMs>,
    pub status: IndexStatus,
}
