# Demo mode

Run from the repository root with sample mail and a temporary profile.

```sh
bun run dev:demo
```

Pass `--demo` to a packaged executable. On macOS use `open -n -a Kisa --args --demo`.
Demo mode can run alongside a normal Kisa. Each launch starts fresh.

## Sample mailbox

[Sample mail](../../app/crates/kisa-demo/data/sample-mail.json) is dated relative to
launch. The four accounts exercise both [mail dialects](mail-engine.md#providers)
and the different ways providers file sent mail.

| Account | Mailbox model | Sent copy |
| --- | --- | --- |
| `maya@fernhill.example` | Other IMAP folders | Kisa appends it |
| `maya.lindqvist@gmail.example` | Gmail labels over All Mail | Server |
| `maya.lindqvist@icloud.example` | iCloud folders | Kisa appends it |
| `maya.lindqvist@outlook.example` | Outlook folders | Server |

- Compare the **Receipts** label in All Accounts and in a single account.
- Open the **Harbor Coffee** conversation to inspect nested quoted replies.
- Try **Copy code** on **Your Nordwind Air sign-in code** in Gmail. The latest
  `OTP-Token` gives `042817`. **Anmeldung bei Fjordrad** in iCloud has a body-only
  code, `073946`, available after the body downloads. Both examples work in All Accounts.

## Isolation and limits

[Profile selection](../../app/crates/kisa-app/src/profile.rs) creates a temporary
directory before looking for an existing mailbox. Setup failure stops the launch.
A normal quit removes that directory. A crash can leave it in temporary storage.

[Startup](../../app/crates/kisa-app/src/start.rs) supplies an in-memory key store,
disables sender brand discovery and gives the engine [in-memory IMAP and SMTP servers](../../app/crates/kisa-demo/src/server).
Kisa seeds account rows and builds the cache and search index through normal sync.
Account setup, signing in again and database import are unavailable.

Demo sends deliver nothing, even to another demo account. No new mail arrives
on its own. Opening an external link or using AI can still contact other services.
Release builds skip update checks in demo mode. A development build can use a
[configured test feed](../../app/README.md#updates-and-releases).
