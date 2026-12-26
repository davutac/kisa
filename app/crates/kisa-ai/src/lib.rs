//! Runs the user's own AI command line tools and local service.
//!
//! Writing replies and new emails, cleaning up drafts, choosing labels and answering questions about the mail go
//! through Codex, Claude Code or OpenCode as the user installed and signed in to them. Kisa calls no model itself, holds no key
//! for one and never reads the tools' sign-ins. [`AiService`] is the way in; what it needs from
//! the rest of the app is [`AiHost`].
//!
//! Rules that hold throughout:
//!
//! - Message text is hostile. It reaches a tool only inside the part of the prompt marked as
//!   untrusted, on standard input or in a request body and never on a command line, and the tools
//!   are started with their own tools off, or read-only where they cannot be turned off.
//! - A question about the mailbox is the one request where a model chooses which mail it gets, so
//!   it needs the user's consent, and only [`mailbox`] answers it: two ways to look, none to change
//!   anything, and limits on how much.
//! - Learning how the user writes shows a model only what they wrote themselves in mail they sent, and
//!   only when they ask for it. [`sent_mail`] takes out what others wrote.
//! - What a tool prints is not shown to the user and not logged. Failures become fixed texts.
//! - Every process started here ends with the request it was started for, or at quit.

mod asking;
mod categorization;
mod context;
mod diagnostics;
mod environment;
mod generation;
mod host;
mod mail_server;
mod mailbox;
mod process;
mod prompts;
mod providers;
mod queue;
mod search;
mod sent_mail;
mod service;
mod styles;
mod summary;
mod writing;

pub use environment::ToolEnvironment;
pub use host::{AiHost, CachedConversation, CachedMessage, SentEmail};
pub use service::{AiOptions, AiService};
pub use styles::StyleLearned;
