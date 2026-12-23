# Demo mode

Demo mode starts Kisa with a made-up mailbox, for screenshots, recordings, and trying the app without an account. It is chosen at launch with the `--demo` switch and lasts for that launch.

```bash
bun run dev:demo
```

A packaged build takes the same switch: `open -n -a Kisa --args --demo`. It runs beside a normal Kisa.

## What it shows

Four accounts of one invented person, one on each provider Kisa connects to, with 45 conversations between them:

| Account | Provider | Read as | Sent copy filed by |
| --- | --- | --- | --- |
| `maya@fernhill.example`, work | Other IMAP | Folders | Kisa |
| `maya.lindqvist@gmail.example`, everyday | Gmail | Gmail's labels over All Mail | The server |
| `maya.lindqvist@icloud.example`, family | iCloud | Folders, under Apple's names | Kisa |
| `maya.lindqvist@outlook.example`, housing and paperwork | Outlook | Folders, under Outlook's names | The server |

Each shows its provider's icon and behaves as that provider does, as far as the engine tells them apart. Between them they hold threads with replies (each reply in the Harbor Coffee rebrand quotes the one before it, as Gmail, Apple Mail and Outlook would, so its last message holds a chain of three), unread and starred mail, designed newsletters and receipts, PDF and image attachments, folders and labels (one nested, and `Receipts` in two accounts, which the sidebar merges), Gmail's Important marker, and mail in Sent, Archive, Spam and Trash. Messages are dated back from the moment the app starts, so the list always reads as today's.

To try **Copy code**, look for **Your Nordwind Air sign-in code** at the top of All Accounts or the Gmail inbox. The three messages have different `OTP-Token` headers. Click the **Copy code** square at the left of the row and paste into a text field. The newest code is `042817`, including the leading zero. The thread becomes read without opening. Copy again to check that it stays read.

For a message without a code header, try **Anmeldung bei Fjordrad** in the iCloud inbox. The six digits stand alone between two paragraphs in the HTML body. Once it downloads, **Copy code** copies `073946`. Both examples also work from All Accounts. With the conversation row focused, press Left and then Enter or Space to copy.

The mail is written out in `kisa-demo`'s `data/sample-mail.json`. Every name and company is invented, and every address is on the reserved `.example` domain (RFC 2606), which no real mailbox or server can have. No message refers to a remote image or any other remote resource.

Because the real engine serves it, each account is meant to behave as one on its provider does: opening, searching, read state, stars, archive, trash and restore, spam, labels (created, renamed, deleted), attachment previews, composing, replying, scheduled sends and undo. Nothing is kept: every launch starts from the same mailbox.

## How it works

The mail engine does not know it is in demo mode. It reaches mail servers through two ports, one for IMAP and one for SMTP (see [the mail engine](mail-engine.md)), and demo mode provides both from memory:

- **IMAP** is `kisa-demo/src/server`: one in-memory server per demo account, answering the session port in one of two ways. As a plain IMAP server it keeps folders and one copy of a message per folder, for the generic dialect. As Gmail it keeps each message once, in All Mail, Spam or Trash, with its labels (`X-GM-LABELS`) and Gmail's own message and thread ids; a move to the Inbox adds the Inbox label in All Mail, and renaming or deleting a label rewrites it on the mail that carries it. Either way UIDs are never reused, and the server offers neither `IDLE` nor `CONDSTORE`, so the engine polls it every two minutes and reads flags again, and the server keeps no state for either.
- **SMTP** accepts every message and delivers none. It hands the message to the account's server, which keeps a copy where the provider does: Gmail in All Mail under the Sent label, in the conversation of the mail it answers, and Outlook in Sent Items. For iCloud and other IMAP the server keeps none, and the engine appends the Sent copy over IMAP, as for the real providers.

Only the four account rows are written at startup, before the engine lists its accounts. The engine then syncs them like any newly connected account and builds the cache, the search index and the thread list itself. The cache is never seeded directly: a change goes to the server first and opening a conversation fetches its bodies, so a cache with no server behind it would fail on the first click.

Mail enters the server one way, as an RFC 5322 message: the sample mail is composed with Kisa's own composer of messages, and a sent copy arrives as the engine appends it. The server reads such a message into the envelope, `BODYSTRUCTURE` and numbered sections that IMAP serves. It reads what that writes and is not a general MIME parser.

Each demo account has a sealed placeholder password, so the engine reads its sign-in the usual way and no code path is special-cased for an account without one. That includes the Outlook account, where a real one keeps a Microsoft refresh token: renewing a token would ask Microsoft's servers. The placeholder is not a secret and is never sent anywhere. It and the demo database's key are sealed with a key kept in memory, so a demo never asks for the keychain.

## What keeps it away from real mail

- **Its own profile.** Before the single-instance lock and before anything looks for the user's data, `kisa-demo/src/profile.rs` makes a new directory in the system's temporary folder. The database, its key, settings, window state, drafts and the theme all live there, so a demo never opens the user's database and can run beside a normal Kisa. If the profile cannot be set up, the app quits instead of starting in the real one.
- **Removed at quit.** Only the directory that launch created is removed, by its exact path. After a crash it stays in the temporary folder for the system to clear.
- **No real accounts.** The Add account window signs in to real servers through its own connector, whatever the engine is given, so Kisa refuses to open it in demo mode, for a new account and for signing in again. With no window, nothing can submit a password or start a Microsoft sign-in. Importing a database is refused too.
- **No network.** The engine's two ports are the only way it reaches a mail server. Update checks are off. What is left is what a user starts: opening a link from a message in the browser, and AI features, which a new profile has not set up.
- **Decided once.** The switch is read from the process arguments at launch. No setting can turn demo mode on or off, and the interface is not told about it.

## Limits

- Mail sent in the demo goes nowhere, including to the other demo accounts.
- No new mail arrives on its own, so there are no new-mail notifications.
- Senders are shown as on any account whose provider has not verified them: the sample mail carries no `Authentication-Results`, so the Gmail account shows no authenticated senders or verified logos.
- The Outlook account cannot be signed in again, like the others, so Microsoft sign-in is not shown.
- The mailbox fills in a moment after launch, as a newly connected account's does, since the engine syncs it then.

## Tests

`kisa-demo/tests` reads the demo mailbox through the real store with the engine's own sync, and checks that mail, replies, labels and sent copies end up as each provider would have them, that accounts stay apart, and that the profile is made in the temporary folder and is the only directory removed.
