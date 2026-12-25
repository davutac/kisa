# Mail engine

Kisa reads mail over IMAP, sends over SMTP and serves lists and search from encrypted
SQLite. Each account has its own sync loop and connections. The same engine runs against
[in-memory servers](demo-mode.md) in demo mode.

| Responsibility | Code |
| --- | --- |
| Provider rules, sync steps, mutations and ports | [`kisa-mail`](../../app/crates/kisa-mail/src) |
| Account lifecycle, connection scheduling and events | [`kisa-engine`](../../app/crates/kisa-engine/src) |
| Server protocols | [`kisa-imap`](../../app/crates/kisa-imap/src), [`kisa-smtp`](../../app/crates/kisa-smtp/src) |
| SQLite connections, migrations and worker threads | [`kisa-db`](../../app/crates/kisa-db/src) |
| Mail queries, writes and projections | [`kisa-store`](../../app/crates/kisa-store/src) |
| Message construction and delivery | [`kisa-send`](../../app/crates/kisa-send/src) |

## Accounts

[Account setup](../../app/crates/kisa-accounts/src) verifies the IMAP sign-in and
mailbox list, then verifies SMTP without sending mail. The service seals the app
password or Microsoft refresh token before storing it. The setup window submits a
password once. No service response or event returns a credential.

**Sign in again** preserves the cache. A replacement app password is checked against
the stored servers and user name. A change of IMAP dialect would invalidate the cache
and is refused.

Microsoft sign-in opens the system browser and uses PKCE. The temporary listener
binds to `127.0.0.1` on an OS-assigned port and accepts only the current attempt's
`state`. It closes on completion, failure, cancellation or timeout. Access tokens stay
in memory. Connections to one account share a renewal. A refused token can be renewed
once. A busy or unreachable token service is a connection failure, so it does not
prompt for a new sign-in.

[Disconnect](../../app/crates/kisa-accounts/src/disconnect.rs) suspends account work and
waits for writers before removing the sign-in. It clears access tokens, cached mail,
search and index state, schedules, drafts, settings and sender trust. Templates survive
without their account reference. The account list is published even if later cleanup
fails. Revoking access at the provider is a separate step.

## Providers

[Server presets](../../app/crates/kisa-shared/src/mail_servers.rs) supply these endpoints.
Choose Gmail for a Workspace domain or Outlook for a Microsoft 365 domain.

| Provider | IMAP | SMTP | Sign-in |
| --- | --- | --- | --- |
| Gmail | `imap.gmail.com:993` TLS | `smtp.gmail.com:465` TLS | App password |
| iCloud | `imap.mail.me.com:993` TLS | `smtp.mail.me.com:587` STARTTLS | App-specific password |
| Outlook.com | `outlook.office365.com:993` TLS | `smtp-mail.outlook.com:587` STARTTLS | Microsoft |
| Microsoft 365 | `outlook.office365.com:993` TLS | `smtp.office365.com:587` STARTTLS | Microsoft |
| Other IMAP | User-supplied | User-supplied | App password |

The IMAP server selects the [dialect](../../app/crates/kisa-mail/src/dialects).

- **Gmail** advertises `X-GM-EXT-1`. Kisa syncs All Mail, Spam and Trash. Other
  folders present label views of the same messages. If All Mail is missing, setup
  refuses the account. A connected account keeps its cache and reports hidden mail.
  In Gmail settings, enable **Labels → All Mail → Show in IMAP**.
- **Generic IMAP** syncs selectable folders except server-marked `\All` and `\Flagged`
  views. Counting those views as real copies could allow deletion of the last real
  copy. Server role attributes take precedence. Without `SPECIAL-USE`, Kisa also
  recognizes common localized folder names.

## Identity and listing

Every mail key includes the lowercased account address. Within an account, a location
is a mailbox path, `UIDVALIDITY` and UID. Several locations can refer to one logical
message. A UID from an earlier validity period cannot identify mail in the new one.

| Dialect | Message ID | Thread ID |
| --- | --- | --- |
| Gmail | `X-GM-MSGID` | `X-GM-THRID` |
| Generic | Hash of `Message-ID`, falling back to date, sender, subject and size | Hash of the first `References` ID, then `In-Reply-To`, then `Message-ID`, falling back to the local message ID |

Generic threading works in any fetch order. A reply with only a non-root
`In-Reply-To` can start a separate conversation. The ID derivation is part of the
on-disk format.

[Listing](../../app/crates/kisa-mail/src/listing.rs) first chooses which copies
contribute to a message, then which messages contribute to a thread. Trash is
excluded while any item is outside Trash. Spam is excluded when another item is
in Inbox. Otherwise Spam can determine the conversation's place even when the
sender's own replies remain in Sent. This keeps new Inbox replies visible.

The row and reader use the same listed messages. [Place membership](../../app/crates/kisa-shared/src/places.rs)
must agree with the [page query](../../app/crates/kisa-store/src/reads/page.rs).
Spam and Trash are excluded from other places. System IDs are distinct from user
labels, whose IDs begin with `u:` and use `/` between levels. The app badge counts
unread Inbox conversations across connected accounts.

## Schema and restart safety

- `mail_accounts` holds connection settings and sealed sign-ins. `mail_mailboxes`
  holds server identity, counts and progress for each folder.
- `mail_message_locations` maps server copies to `mail_messages`. A metadata upsert
  preserves the body, full headers and row ID. FTS5 uses that row ID for
  `mail_messages_fts`. Triggers keep subject, sender address and body text in sync.
- [Projection writes](../../app/crates/kisa-store/src/projections.rs) update message
  labels and `mail_threads` in the transaction that changes the underlying copies.
  A reader cannot see half of a change.
- `mail_changes` holds what the user did and the server does not have yet.
  See [Changes](#changes).
- `mail_labels` holds the catalog and local colors. `mail_inline_images` and
  `mail_body_codes` are keyed by account and message, with a section for each image.

[Shipped migrations](../../app/crates/kisa-db/migrations) are hash-checked. Add new
ones to [`migrate.rs`](../../app/crates/kisa-db/src/migrate.rs) and preserve older readers.
Rollback replaces the executable while keeping the database. See [mailbox compatibility](../../app/README.md#the-electron-apps-mailbox).

## Sync

Each account has a foreground IMAP connection, a background connection and an optional
second watch connection. Take the connection before the account's cache lock. Background
sync releases the lock between mailboxes and backfill steps so foreground actions can
proceed. Closing a window can stop waiting for a result while supervised work finishes.

### Catch-up and indexing

1. **Discover mailboxes.** Refresh the label catalog. A removed Gmail label is stripped
   from cached copies. A possible rename triggers a bounded label reread because Gmail
   can rename a label without reporting a change to the messages.
2. **Catch up.** A new mailbox or changed `UIDVALIDITY` starts a fresh walk at the
   server's `UIDNEXT`. Otherwise fetch arrivals from the saved `UIDNEXT`, refresh
   flags and reconcile vanished copies. Advance the high-water marks after those writes.
   A failed pass can still publish what earlier steps committed.
3. **Reconcile moves.** Remove a vanished location when found. Delete a message left
   without locations only after a complete pass, so a copy found later in another
   folder keeps the same ID and body. Skipping an inaccessible secondary folder
   prevents that cleanup. Failing to open Inbox or Gmail's All Mail fails the pass.
4. **Backfill.** The [background cycle](../../app/crates/kisa-engine/src/cycle.rs)
   spends up to a 20-second budget starting further steps before checking new mail
   again. Each round can reread labels, walk up to 500 older messages' metadata and
   fetch up to 25 recent bodies. Bodies from the past 365 days get priority.
   Older bodies follow when the metadata walk and recent work are complete.

The skeleton floor moves toward UID 1. Sparse UID ranges are searched with a widening
window. The new floor and its batch commit together, including an empty final range.
Flag and label cursors likewise advance with the writes they cover. Replaying a range
must neither erase downloaded content nor announce old mail as new.

### Staying current

With `CONDSTORE` the engine requests changes since the saved modification sequence.
Otherwise a background pass rereads the newest 500 cached copies and rotates through
up to 2,000 older ones per mailbox. Once the skeleton is complete,
[count checks](../../app/crates/kisa-mail/src/sync/drift.rs) verify discrepancies against
a second unchanged server status. Missing copies are repaired in batches. Unread
discrepancies trigger a flag reread.

When caught up, Kisa uses `IDLE` on Inbox and, where available, Sent or Gmail's All Mail.
Inbox arrivals trigger another pass. Other reports refresh the relevant mailbox.
Watches last up to five minutes before a full pass covers unwatched folders.
Without a usable watch, Kisa polls every two minutes. See the [IMAP measurements](../research/2026-11-21-gmail-imap-probe.md)
and [push research](../research/2026-11-24-imap-push-in-other-clients.md).

Failures back off from five seconds to five minutes unless the server supplies a delay.
A refused sign-in pauses the account. Repeated catch-up failures and hidden mail have
distinct index statuses. A successful catch-up clears the problem.

Only a newly cached message from incremental sync can trigger [notifications](notifications.md).
New Inbox conversations can also enter [automatic categorization](ai-writing.md#applying-labels).

## Bodies

The [MIME planner](../../app/crates/kisa-mail/src/mime_structure.rs) limits depth to 16,
parts to 500, individual text parts to 5 MiB and total text to 8 MiB. Oversized text
parts can appear as attachments. For alternative renditions Kisa prefers HTML and
indexes its flattened text. [IMAP limits](../../app/crates/kisa-imap/src/limits.rs)
also bound actual responses after decompression.

A speculative `peek_thread` reads only cached content and leaves mail unread. Opening
a conversation can fetch missing text on the foreground connection. The first display
can defer marking it read and loading missing inline images. Offline, the reader uses
what is cached. Embedded `cid:` images have an account-scoped cache and retention
policy. [Other attachment bytes](attachment-handling.md) are fetched on demand.

`kisa-html` prepares each message document. `kisa-webview` isolates it, disables
scripts and blocks remote requests. Image consent permits HTTPS images. Persistent
sender trust applies only to authenticated mail outside Spam. Kisa checks Gmail's
topmost `Authentication-Results` for an aligned DMARC pass. A sender-supplied address
alone never establishes trust. Web links open in the system browser.

The reader separates [quoted replies](../research/2026-11-27-quoted-replies.md)
into expandable sections and offers original colors when [dark mode](../research/2026-11-27-email-dark-mode.md)
adjusts a message's appearance.

### One-time codes

Incremental metadata includes `OTP-Token`. Kisa accepts one valid header with an
HTTPS origin. The [body detector](../../app/crates/kisa-text/src/body_code.rs) can
also recognize an unambiguous six-digit code in a short message. The store saves
its UTF-16 offset with the body and the thread row identifies the message to use.
A newer unchecked message suppresses an older code. Copy looks up the current
message again, validates the code and requests a read-state change only after a
successful clipboard write.

## Changes

**A change survives a quit, a crash and a lost connection.** Marking read, starring,
labels, archive, trash, spam and permanent deletion are saved in `mail_changes` before
the server is asked. One [task per account](../../app/crates/kisa-engine/src/changes.rs)
carries them out in order. Each is over only once the server has it or has refused it for
good. The next start goes on with what is left. Quitting waits up to a minute until everything
asked for is saved, and gives the last changes three seconds more. Creating, renaming and
deleting labels is not saved this way: the dialog waits for the server.

The UI shows a change as done at once. `MailChangesWaiting` names the changes that no
window waits for, so the lists also show them after a restart. The cache itself follows
the server: [mutations](../../app/crates/kisa-mail/src/mutations.rs) go to the server
first, then reread affected copies or refresh both ends of a move. Unread counts from
the cache, such as the app badge, change only then. Bulk work groups unique
conversations by account in rounds of up to 200. The UI asks for each account by itself, so an
offline one does not keep back what another refused.

- Changes are saved in the order the user made them. Each takes its place in line where the
  UI calls the service, since requests then run side by side.
- A change names its messages, so mail that arrives before it is carried out is left alone.
- `attempts` is raised right before the server is first asked for anything, together with
  where the messages were (`copies`), how the mailboxes were numbered, which messages were
  already as asked, and where an earlier move took them from (`found`). A change with an earlier attempt may be partly or fully
  done. Kisa then rereads the folders it touches, compares them with `copies`, and does what
  is left, so nothing is filed twice.
- A change to mail in a mailbox that the server numbered afresh waits until sync has found the
  mail again. So does one begun before, if a mailbox it may have filed mail in was numbered afresh.
- Servers pass over a message that another app moved first without a word. When one is missing
  afterwards, Kisa reads every mailbox once and makes the change where the message is now. If it
  is in none while a folder is new or not read through, the change waits for sync.
- After a refusal, Kisa reads the mailboxes touched, since a part may have been done.
- A change that is done stays for ten minutes, or until the next start, so that Undo knows
  what it acted on.
- One that cannot be read, being damaged or from a newer version, is skipped.
- A lost connection is retried with growing pauses, and at once when the network returns or
  the user refreshes. Throttling waits as long as the server says. A refused sign-in waits
  for a new one. Another change ends neither wait. After 20 attempts, the last of which reached
  the server, or five local faults in a row, the change is given up so that it does not hold up
  those after it.
- A change given up or refused disappears from the lists. The window that waits reports it.
  Otherwise `MailChangeFailed` does, except for marking read by opening (`is_quiet`).
- [Undo](undo.md) removes a change the server was not asked for. Otherwise it is a change of
  its own that follows. A change given up stays for as long as one that is done, so that its Undo
  finds what was done of it. An Undo that finds no change does nothing.
- Disconnecting an account deletes its changes. Importing a database drops those in it: the app
  it came from still makes them.

How a change is made on the server:

- On Gmail, label changes update the All Mail copy. On generic servers, adding a
  label copies mail to a folder. Removing the label moves the last live copy to
  Archive if necessary. Deleting a folder first moves its contents to Archive.
- Moves use `UID MOVE` when possible. Otherwise Kisa copies before deleting the
  source. `UIDPLUS` permits a targeted expunge. Without it, Kisa must temporarily
  clear unrelated deletion flags before expunging and restore them afterward.
- Report spam leaves the user's own sent mail and drafts in place. Permanent deletion
  targets copies in Spam or Trash and leaves copies elsewhere alone.

## Search

Search runs locally. Before a body downloads, only its cached metadata can match.
The search bar accepts `from:`, `to:`, `subject:`, `after:`, `before:`, `has:attachment`
and `is:starred`. `after:` includes its day and `before:` does not. Both take `2026-03-01`,
or a month or year alone for its first day. The UI turns days into times in the computer's
time zone, so the store compares only times. One message must match the days, the sender,
the recipient and the subject together. If the index has not reached the days asked for,
the results say so.
The active place and unread toggle supply label and read-state filters.
[Word searches](../../app/crates/kisa-store/src/search/threads.rs) rank subject and
sender matches above body matches and account for recency. Filter-only results
use date order. See [mail lists](mail-list.md) for mailbox paging and selection.

## Sending

`kisa-send` prepares MIME, recipients, signatures and attachments. SMTP envelope
recipients include Bcc. The transmitted message omits the Bcc header.
[`kisa-smtp`](../../app/crates/kisa-smtp/src/lib.rs) distinguishes connection loss
before the server accepts `DATA` from loss afterward. The latter can mean delivery
succeeded. **Never automatically resend an unknown outcome.**

A reply or forward is written only about the message it names. If that is gone, it needs
attention: another message of the conversation has other text and files.

Every message is stored before it is sent. One the user sends now is a scheduled message
that is due when the Undo delay has passed. The same worker delivers both, so they share
the rules for [retries and recovery](scheduled-mail.md#delivery-and-recovery).

A server can accept the message for some recipients and refuse others. The window that
sent the message reports the refused addresses. Scheduled delivery treats that as sent.
Failure to refresh Sent cannot change a confirmed send into a failed one.

Gmail and Outlook file their own sent copies. Outlook can assign a different
`Message-ID`, so Kisa checks again after 3 and 15 seconds. For iCloud and other
IMAP accounts, Kisa checks Sent for the ID before appending a missing copy.
See [Undo send](undo.md#undo-send) for the delay and [scheduled mail](scheduled-mail.md)
for attempts and reconciliation.
