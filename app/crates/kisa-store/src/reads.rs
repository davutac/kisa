//! What the UI reads from the cache: list pages, counts, conversations and labels.
//!
//! Every function runs as one job on the reading connection and is scoped to the accounts it is
//! given: two accounts can hold the same thread and message ids.

mod attachments;
mod code;
mod conversation;
mod counts;
mod excerpt;
mod headers;
mod labels;
mod notifications;
mod page;
#[cfg(test)]
pub(crate) mod plans;
mod sent;
mod summary;

pub use attachments::{read_attachment, to_attachment_summary};
pub use code::read_thread_code;
pub use conversation::{Conversation, MessageSource, read_conversation};
pub use counts::{read_unread_badge_count, read_unread_counts, read_unread_labels};
pub use excerpt::{
    ThreadExcerpt, ThreadExcerptMessage, read_thread_excerpt, read_thread_label_ids,
};
pub use headers::read_message_headers;
pub use labels::read_label_catalog;
pub use notifications::{NotificationMessage, read_notification_messages};
pub use page::{THREAD_PAGE_SIZE, read_thread_page};
pub use sent::{SentMessage, count_sent_messages, read_sent_messages};
pub use summary::{format_mailbox, label_name, read_thread_summaries};

pub(crate) use summary::{SUMMARY_COLUMNS, read_summary};
