//! Bringing the cache up to date with the server, in bounded and resumable steps.
//!
//! Every step saves what it read in one transaction with the progress it made, so work cut short
//! anywhere is repeated, never skipped.

mod account;
mod bodies;
mod discovery;
mod drift;
mod flags;
mod mailbox;
mod metadata;
mod relabel;
mod scope;
mod skeleton;

pub use account::sync_account;
pub use bodies::{
    BODY_BATCH_SIZE, BODY_HEADER_FIELDS, body_step, fetch_bodies, load_thread_bodies,
};
pub use discovery::{Discovery, by_mailbox_priority, discover_mailboxes, to_imap_mailbox};
pub use drift::DriftMemory;
pub use flags::{FLAG_HEAD_SIZE, FLAG_SLICE_SIZE, RereadCopies, reread_copies};
pub use mailbox::{FlagReread, MailboxSync, sync_mailbox};
pub use metadata::to_message_metadata;
pub use relabel::{relabel_step, start_relabel};
pub(crate) use scope::settle;
pub use scope::{SyncObserver, SyncScope, merge_thread_changes};
pub use skeleton::{SKELETON_BATCH_SIZE, skeleton_step};
