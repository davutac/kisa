# Undo

Each window offers one Undo at a time. A new offer replaces the previous one.
Use the toast button, `Mod+Z` or `Z`. Text fields and editors keep their own undo history.

## Mail changes

The [mailbox action](../../app/crates/kisa-ui/src/mailbox/actions.rs) updates the visible
rows and offers Undo for eight seconds. Undo shows the reversal immediately. The engine
drops a [saved change](mail-engine.md#changes) the server was not asked for yet. Otherwise
the inverse is saved behind it and carried out next, also after a restart. It changes only
the messages the action changed, and not mail that arrived since or that was already so:
labelled, archived or in Trash. A refusal withdraws the
offer. An inverse that waits for the refused change is dropped with it if the server did
none of it, and otherwise takes back the part that was done.
After a partial bulk failure, Undo leaves out the conversations known to have failed.

| Action | What Undo does |
| --- | --- |
| Add or remove a user label | Restore the previous membership |
| Archive | Return to Inbox the messages that were there |
| Trash or Report spam | Restore the moved messages as described below |
| Mark as not spam | Move the conversations back to Spam |

Gmail restores to Inbox. On other IMAP accounts, Kisa remembers each moved copy's
original folder in memory, up to 10,000 messages per account, for Archive too. A restore
that has begun keeps them on disk until it is done. It uses those origins while available and falls back to Inbox when they are missing, including after
restart. A copy already in Archive, Trash or Spam before the move stays there when Kisa can
identify the moved copies. Report spam leaves sent mail and drafts alone.

Read state and stars can be changed again with the same control. Move to Inbox has
Archive as its reverse. Permanent deletion from Spam or Trash requires confirmation
and has no inverse.

## Undo send

**Settings → General → Sending** offers Off, 5, 10, 20 or 30 seconds. The default is
10 seconds. This delay replaces the ordinary eight-second window for a send.

[`kisa-send`](../../app/crates/kisa-send/src/scheduled/sends.rs) stores the message and
copies of its files on disk, due when the delay ends. **From then on it goes out whatever
happens to the window or to Kisa.** Its [draft](mail-drafts.md) is hidden and protected
from edits. Undo makes it a draft again and reopens it. Only the window that sent the
message can undo it, from the moment it is sent. Once sending begins, Undo is too late.

| What happens | Result |
| --- | --- |
| The server takes the message | The draft is removed, including when some recipients were refused |
| The server refuses it | It is a draft again, and the window says why |
| No connection, or the server is busy | It moves to [Scheduled](scheduled-mail.md) and goes out later |
| The connection fails after handoff | It moves to Scheduled, and Kisa looks for it in Sent. The window says that it may have been sent. It is never sent again unasked |
| Kisa quits during the delay | The delay ends and the message goes out, unless Undo was pressed. Quitting waits up to ten seconds for it |
| Kisa crashes, or quitting does not wait long enough | The next start goes on with it as scheduled mail |

A conversation can take a new reply while an earlier one is on its way. The earlier one
can then no longer become the conversation's draft. Undo is too late for it, and if the
server refuses it, it waits in Scheduled with an attention mark, and the window says so.
