//! What one server may cost, and how long it may take.
//!
//! Sizes apply to what the protocol reads, so to data after `COMPRESS=DEFLATE` was undone.

use std::time::Duration;

/// Attachments are the largest legitimate literals; Gmail caps a message at about 35 MB.
pub(crate) const LITERAL_BYTES: usize = 64 * 1024 * 1024;

/// One whole response: its lines and every literal in it.
pub(crate) const RESPONSE_BYTES: usize = 96 * 1024 * 1024;

/// Everything one command keeps from the responses to it.
pub(crate) const COLLECTED_BYTES: usize = 256 * 1024 * 1024;

/// Rows one command keeps: listed mailboxes, fetched messages.
pub(crate) const COLLECTED_ROWS: usize = 1_000_000;

/// UIDs one search may answer with, far beyond any real mailbox.
pub(crate) const SEARCH_RESULTS: usize = 1 << 24;

/// Values in one response. A line of `1 1 1 …` costs far more to hold than its bytes.
pub(crate) const TOKENS: usize = 1_000_000;

/// Lists inside lists. What reads a response may recurse as deep as this and no deeper.
pub(crate) const DEPTH: usize = 100;

/// Numbers in all part numbers of one message's structure together. Each part's number repeats
/// those of the parts around it, which neither limit above bounds.
pub(crate) const PART_NUMBER_COMPONENTS: usize = 4_000_000;

pub(crate) const CONNECT: Duration = Duration::from_secs(30);

pub(crate) const GREETING: Duration = Duration::from_secs(16);

/// The TLS handshake after STARTTLS.
pub(crate) const UPGRADE: Duration = Duration::from_secs(10);

/// Silence with a command under way, after which the connection counts as lost.
pub(crate) const SILENCE: Duration = Duration::from_secs(2 * 60);

/// How long one IDLE runs before it is ended and started again: that shows the connection still
/// works, and stays far inside the 29 minutes a server must allow (RFC 2177).
pub(crate) const IDLE_RUN: Duration = SILENCE;

/// How long a server gets to end an IDLE Kisa asked it to end. A healthy one answers in a round
/// trip. One that does not is usually a connection that died while the computer slept: it is
/// given up, so the cycle that asked does not wait behind it for [`SILENCE`].
pub(crate) const IDLE_END: Duration = Duration::from_secs(5);

/// How long a server gets to answer `LOGOUT`. Quit and disconnect close every connection, and a
/// server that does not answer, or a network that has gone, must not hold them.
pub(crate) const LOGOUT: Duration = Duration::from_secs(1);

/// How long before its access token expires a connection stops being offered for more work.
/// Exchange Online answers the first command after the expiry with `BYE`, failing whatever that
/// command was.
pub(crate) const EXPIRY_LEAD: Duration = Duration::from_secs(2 * 60);

/// How long before the expiry a connection in the middle of its work takes no more commands.
pub(crate) const EXPIRY_CUTOFF: Duration = Duration::from_secs(30);
