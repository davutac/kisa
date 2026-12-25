# Local drafts and signatures

Drafts live in the encrypted SQLite database on this device. Kisa does not sync them
to the provider's Drafts folder.

## New mail and Stash

New messages have independent IDs and can be stashed before a sender is selected.
A recipient, subject, body or attachment makes a form worth keeping.

- **Stash** (`Mod+S`) puts the message aside and starts another with the same sender.
  On an empty form it opens the stash picker if there are saved messages.
- **Open Stash** (`Mod+Shift+P`) lets you choose a draft. Kisa sets the current message
  aside first. The opened draft disappears from the picker but remains saved until
  it is updated, sent or discarded. A crash can still lose edits made since the last save.
- **Leave** (`Escape` or navigation) saves a nonempty message before moving away.
  A failed save keeps the form open.
- **Discard** (`Mod+D`) removes the draft after confirmation when there is content.
- **Schedule** keeps the draft out of Stash until the schedule is cancelled.
  See [scheduled mail](scheduled-mail.md) for what happens to its attached files.

[Stash](../../app/crates/kisa-ui/src/compose/stash.rs) handles a failed background save
without overwriting a new message the user has already started typing.

## Replies and forwards

There is one draft per account and conversation. Starting a reply or forward saves
the action and source message immediately. The [reply session](../../app/crates/kisa-ui/src/reply/session.rs)
saves edits after 450 ms of inactivity. Closing keeps a draft with text, attachments
or changed recipients. An untouched set of suggested recipients alone leaves no draft.

[Recipient selection](../../app/crates/kisa-text/src/reply_recipients.rs) starts from
the selected message's Reply-To or From address. When that leaves only the sender's own
account, the reply continues to the original To recipients. Reply all includes the
other To and Cc addresses, deduplicates them and excludes the account itself and Bcc.
It is offered when [at least two recipients remain](../research/gmail-reply-all-visibility.md).

The main window and a separate conversation window receive draft changes. An unchanged
editor writes nothing on close. A send or discard removes the draft in both windows and
prevents a pending save from recreating it. A message [being sent](undo.md#undo-send)
hides its saved draft, and the conversation can take a new one. Disconnecting an account removes its drafts.

## Signatures

Each account can have a Card or Freeform signature and a preference for including it
on replies and forwards. The draft keeps a snapshot separate from the editable body,
so a signature alone cannot make a blank message sendable. A user can remove or
restore it on an individual message. Editing the account signature leaves existing
saved snapshots intact.

[Delivery](../../app/crates/kisa-send/src/signature.rs) puts the signature after the
authored text and before quoted mail. A signature image is an account-owned asset
referenced by Content-ID. Kisa keeps images that saved drafts still need when the
account signature changes. Ordinary [file attachments](attachment-handling.md#outgoing-mail)
have their own lifetime.
