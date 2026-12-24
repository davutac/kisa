# New mail notifications

Notifications are enabled by default for each account. [The engine](../../app/crates/kisa-engine/src/arrivals.rs)
reports messages first cached during incremental sync. Initial indexing, rebuilding
a mailbox after a UID validity change, moving known messages and changing flags
do not count as arrivals.

The [store query](../../app/crates/kisa-store/src/reads/notifications.rs) considers the
last 25 arrival IDs and returns up to five unread Inbox messages for that account.
It checks each arriving message's own labels and notification preference.
A saved change that removes a thread, marks it read or takes it out of Inbox closes
matching alerts by account and thread. Returning it to Inbox does not replay them.

## Content and actions

[`kisa-services`](../../app/crates/kisa-services/src/notifications.rs) prepares the
notification and handles actions. [`kisa-app`](../../app/crates/kisa-app/src/notifications.rs)
uses `rune_notify` for system delivery. A click received during startup waits for
the mail services. The operating system controls which alerts and buttons it shows.

- Ordinary alerts use bounded sender, subject and preview text. Kisa removes control
  and bidirectional characters and escapes the preview for Linux notification markup.
- A sender logo must already be cached and pass the arriving message's authentication
  checks. An alert never contacts the sender to look up a logo.
- Clicking an ordinary alert or choosing **Open** opens that account's conversation
  in a separate window. **Mark as read** and **Trash** act through the mail engine
  without opening a window.

## One-time codes

A message with a [recognized code](mail-engine.md#one-time-codes) gets a copy action
instead of a subject and preview. If a body check is pending, the engine can fetch
the missing text for a message up to 128 KiB and rechecks eligibility afterward.
A sign-in hint together with six consecutive digits suppresses both subject and
preview even when the code is ambiguous. A message without its own detected code
still opens normally.

Clicking a code alert looks up the latest available code in the conversation.
Only a successful clipboard write triggers a request to mark it read. On copy
failure Kisa shows a silent alert. **Open** still opens the conversation.
