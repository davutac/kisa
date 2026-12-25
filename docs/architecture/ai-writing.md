# AI writing, categorization and search

Kisa uses the user's installed command-line tools and their existing sign-ins. **The selected
provider receives mail content.** Search with AI is the exception: it sends only the words typed.
Automatic categorization can send mail for each new conversation without another prompt. It starts
off and is enabled separately for each account.

## What leaves the device

| Action | Data supplied to the provider | Result |
| --- | --- | --- |
| Create reply | Cached conversation, writing preferences and optional instructions | Replaces the reply body for review |
| Clean | Draft subject and body, writing preferences and optional instructions | Revised draft text |
| Categorize | Conversation, user label IDs and names, and current membership | Up to three existing labels to add |
| Search with AI | The words in the search bar, the date and the time zone | Search filters and words |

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
  uses `claude --print` with tools and session persistence disabled.
- **OpenCode** uses the local shared service in version 2.2 or later within 2.x.
  Kisa can start the service and leaves it running. Generation uses the stateless text
  endpoint with the selected provider, model and optional variant.

## Searching in plain words

With two or more words in the search bar, **Search with AI** or `Mod+Enter` asks the
provider to turn them into the filters in [Search](mail-engine.md#search). Nothing is sent
while you type, and plain Enter never asks a model. The provider sees no mail, address,
contact or label. A name stays a name, and the local index matches it.

[`search.rs`](../../app/crates/kisa-ai/src/search.rs) rejects the whole answer if a day is
invalid or the range is empty, because dropping a filter would silently search for something
else. The filters then appear in the bar, where you can remove them, and the search runs
locally. **Back to your words** restores what you typed. Editing the text while waiting
discards the answer.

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
