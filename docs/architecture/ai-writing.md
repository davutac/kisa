# AI writing, categorization and Ask AI

Kisa uses the user's installed command-line tools and their existing sign-ins. **The selected
provider receives mail content.**
Automatic categorization can send mail for each new conversation without another prompt. It starts
off and is enabled separately for each account.

## What leaves the device

| Action | Data supplied to the provider | Result |
| --- | --- | --- |
| Create reply | Cached conversation, writing preferences and optional instructions | Replaces the reply body for review |
| Clean | Draft subject and body, writing preferences and optional instructions | Revised draft text |
| Categorize | Conversation, user label IDs and names, and current membership | Up to three existing labels to add |
| Ask AI | The words in the search bar, the date, and the mail the model searches for and reads | Search filters, or a short answer and the conversations it rests on |

Create reply works for Reply and Reply all. Clean also works for forwards and new mail.
Neither writing action sends the email. Clean keeps the original version. If you edit
the draft while waiting, the result stays in the version list until you choose it.

Settings save the active provider, each provider's
model and generation option, and standing instructions. Instructions for one request
take precedence over those preferences.

[`kisa-ai`](../../app/crates/kisa-ai/src) separates its fixed task and output instructions
from untrusted message text and label names. It decodes the provider's structured answer
locally and strips line breaks and following text from a generated subject.
[Conversation context](../../app/crates/kisa-ai/src/context.rs) uses the account and thread
together. It takes the latest 50 messages, with body limits of 12,000 UTF-16 units per
message and 60,000 overall. Recent messages get the budget first.

## Providers

- **Codex** uses `codex app-server` for account and model discovery and `codex exec` in
  ephemeral, read-only mode for generation. It ignores the user's `config.toml` and turns
  off the shell, web search, connected apps and plugins. Otherwise a model reading untrusted
  mail could be offered the user's MCP servers and accounts. Settings installed by
  an administrator still apply. Before each request Kisa asks `codex app-server` which model
  provider the user chose and passes that on, so mail never goes to a different service. If
  this cannot be read, or the provider's key is written in `config.toml`, nothing is sent.
- **Claude Code** reports account and model information during initialization. Generation
  uses `claude --print` with tools and session persistence disabled. For a question about the
  mailbox it gets Kisa's two tools and no others.
- **OpenCode** uses the local shared service in version 2.2 or later within 2.x.
  Kisa can start the service and leaves it running. Generation uses the stateless text
  endpoint with the selected provider, model and optional variant. The service loads its models
  after the first request that needs them, so Kisa asks again for up to ten seconds while a model
  is unknown.

## Ask AI

With two or more words in the search bar, **Ask AI** or `Mod+Enter` hands them to the provider. The
model decides what helps:

- **A list**, for words such as "emails from Anna since March". The model gives
  [filters](mail-engine.md#search), which appear in the bar where you can remove them. The search
  itself runs locally, so it finds all matching mail. **Back to your words** restores what you typed.
  [`search.rs`](../../app/crates/kisa-ai/src/search.rs) refuses the whole list if a day is invalid or
  the range is empty, because dropping a filter would silently search for something else.
- **An answer**, for questions such as "how much was my last invoice?". The model looks through the
  mail and answers in a few sentences, with the conversations it relied on.

Filters already in the bar apply to everything the model finds, so a list can be followed by a
question about it. Nothing is sent while you type, and plain Enter never asks a model.

The first time, Kisa asks whether AI may read the mail. The permission is stored with the AI
settings, covers every provider, and can be withdrawn under **Settings > AI writing**. The service
checks it for each question, not only the interface.

The model gets two tools and can change nothing with them:

- `search_mail` runs the local [search](mail-engine.md#search) and gives up to 20 conversations.
- `read_conversation` gives the text of one conversation. It fetches missing bodies first.

[`mailbox.rs`](../../app/crates/kisa-ai/src/mailbox.rs) enforces the limits, whatever the model
asks for. A question covers the accounts on screen, without Spam and Trash. It allows 20 calls,
60,000 characters of search results and conversations together, and 20,000 for one conversation. The model never sees
Kisa's own ids. It gets `c1`, `c2` and so on for what a search found, and can read nothing else.
Messages with one-time codes are not left out. Attachments are not read.

How the calls reach Kisa depends on the provider:

- **Codex and Claude Code** connect to a [local server](../../app/crates/kisa-ai/src/mail_server.rs)
  that speaks the Model Context Protocol. It listens on `127.0.0.1`, on a port the operating system
  picks, and ends with the question. Each question has its own random token, handed over in an
  environment variable because other programs can read a command line. The app keeps the protocol
  library out of its log, since it could write down mail.
  Kisa's instructions take the place of Codex's own, which are about writing code, and Codex does not
  add the time zone or folder of the computer.
- **OpenCode** is asked step by step. Each answer names the next searches and reads, or is the final
  one, for at most 8 steps. OpenCode's own sessions could call tools, but would keep the mail in its
  history.

Kisa turns off Claude Code's side traffic for every AI feature. Otherwise it would send the prompt to a
second model to name the session, and end later.

OpenCode cannot hold a model to the shape of an answer. For every AI feature, Kisa therefore asks once
more when an answer cannot be read.

Mail can contain text that tries to steer the model. It cannot send, change or delete anything, and
its answer appears as plain text without links. An answer given without looking at any mail is
refused, and only conversations that the question found can appear under **Based on**.

The answer is in the language of the question, whatever language the mail is in. Models sometimes slip
here, so each one also names the language it wrote in, and adds a translation to the same response if it
is the wrong one. Kisa then shows the translation.

Stopping, closing the search bar, changing what is in it or disconnecting an account ends the question.
Opening a conversation keeps the answer for the next time the bar opens.

## Applying labels

Manual categorization works independently of the automatic setting. Incremental sync
can enqueue a conversation that starts with an Inbox arrival. Backfills and subsequent
replies to an existing conversation do not qualify. The in-memory queue tries each
account and thread once per run. Manual and automatic requests share one permit for
label generation.

[Categorization](../../app/crates/kisa-ai/src/categorization.rs) can fetch missing bodies
before reading the cache. An empty selection makes no change. An empty ID, a duplicate,
an unknown ID or more than three IDs invalidates the entire answer. Kisa rechecks the
automatic setting before applying an automatic result, reads current membership again
and adds only missing labels. It never creates or removes a label on the model's behalf.
