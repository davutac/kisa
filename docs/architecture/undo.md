# Undo

Each window offers one Undo at a time. A new offer replaces the previous one.
Use the toast button, `Mod+Z` or `Z`. Text fields and editors keep their own undo history.

## Mail changes

The [mailbox action](../../app/crates/kisa-ui/src/mailbox/actions.rs) updates the visible
rows and offers Undo for eight seconds. If the user acts before the server replies,
Kisa shows the reversal immediately and waits for the response before sending the
inverse. A refusal withdraws the offer. After a partial bulk failure, Undo applies
only to conversations the server changed.

| Action | What Undo does |
| --- | --- |
| Add or remove a user label | Restore the previous membership |
| Archive | Return the affected conversations to Inbox |
| Trash or Report spam | Restore the moved messages as described below |
| Mark as not spam | Move the conversations back to Spam |

Gmail restores to Inbox. On other IMAP accounts, Kisa remembers each moved copy's
original folder in memory, up to 10,000 messages per account. A restore uses those
origins while available and falls back to Inbox when they are missing, including after
restart. A copy already in Trash or Spam before the move stays there when Kisa can
identify the moved copies. Report spam leaves sent mail and drafts alone.

Read state and stars can be changed again with the same control. Move to Inbox has
Archive as its reverse. Permanent deletion from Spam or Trash requires confirmation
and has no inverse.

## Undo send

**Settings → General → Sending** offers Off, 5, 10, 20 or 30 seconds. The default is
10 seconds. This delay replaces the ordinary eight-second window for a send.

[`kisa-send`](../../app/crates/kisa-send/src/held_sends.rs) holds the prepared message
and its attachment bytes in memory. Its [draft](mail-drafts.md) stays saved, hidden and
protected from edits. Undo cancels the hold and reopens the draft. Expiry or a normal
quit releases the message for delivery. Once sending begins, Undo is too late.

Confirmed delivery removes the draft, including when the server refused only some
recipients. A failure leaves the draft available. A crash during the hold leaves a
draft on restart, with no pending timer to send it. If the connection failed after
handoff, check Sent before trying again.
