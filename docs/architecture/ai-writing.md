# AI writing, summaries, categorization and Ask AI

Kisa uses the user's installed command-line tools and their existing sign-ins. **The selected
provider receives mail content.**
Automatic categorization can send mail for each new conversation without another prompt. It starts
off and is enabled separately for each account.

## What leaves the device

| Action | Data supplied to the provider | Result |
| --- | --- | --- |
| Create email | Your notes, the subject if you wrote one, and the [writing style](#writing-style) with its examples, or all of them on Auto | A version of the email, with a subject if you wrote none |
| Create reply | Cached conversation, writing preferences, optional instructions and the writing styles as above | A version of the reply |
| Learn a writing style | Up to 60 recent emails you sent, with their subjects and recipients | New or rewritten writing styles |
| Clean | Draft subject and body, writing preferences and optional instructions | Revised draft text |
| Summarize | Cached conversation, your address, your summary instructions and the date | A summary in the form the model finds fitting |
| Categorize | Conversation, user label IDs and names, and current membership | Up to three existing labels to add |
| Ask AI | The words in the search bar, the date, and the mail the model searches for and reads | Search filters, or a short answer and the conversations it rests on |

Create email works for new and scheduled mail, Create reply for Reply and Reply all. Clean works for
all of them and for forwards. No writing action sends the email.

Each result becomes a version beside your original, so you can compare them and go back. A strip
under the text lists them once there is more than one to choose from. If you edit a version, your
text is kept as an Edited version before another takes its place. Dismissing a version returns to
the one before it. If you edit the draft while waiting, the result stays in the strip until you
choose it.

An email cannot be sent or closed while AI is writing. Stop, or dismissing the version that is still
being written, ends the wait, and its text is dropped if it still comes. The provider's tool is not
stopped by this: it finishes on its own or runs into its time limit.
[`versions.rs`](../../app/crates/kisa-ui/src/compose/versions.rs) holds these rules for all three
actions.

**Create email** turns rough notes into a finished email. The notes can be in any order, and a
correction in them overrules what it corrects. The recipients and the text already in the email are not
sent, so the greeting uses a name only if the notes give one. A subject you wrote stays as it is. One
that AI wrote may change when you create the email again.

Both Create actions open a panel over the toolbar, with room for notes and a choice of
[writing style](#writing-style). On Auto the model picks the style that fits best, and the version is
named after it. While the panel is open, the keys that send create the text instead. The panel shows that
AI is writing, with a Stop button, and closes when the text is there. It keeps your notes and style, so
you can try another style. Closing it sooner does
not stop AI: the strip shows the progress then. If creating fails, or the model writes nothing, the panel says why, next to the button
to try again.

Notes are never saved with a draft. Kisa asks before notes for a new email go that no text was created
from, whether the email is closed, stashed or replaced, or the app quits. Notes for a reply are kept with
their account's conversation, in memory only: they are there again when it is opened, also if the reply had
no text yet and its draft was dropped, until the reply is
sent or discarded, the account is disconnected, or the app quits.

Settings save the active provider, each provider's model and generation option, and standing
instructions for replies, for Clean and for [summaries](#summaries). Create email uses fixed ones.
Instructions for one request take precedence over those preferences.

**Settings > AI** has the provider and what concerns reading mail: the permission for
[Ask AI](#ask-ai) and the instructions for summaries. **Settings > Writing** has what concerns writing: the
styles, and the instructions for replies and for Clean.

The dialog for standing instructions opens with the ones in use. Until you change them those are
[Kisa's own](../../app/crates/kisa-shared/src/ai_instructions.rs), which are stored as an empty text, so a
later version of Kisa can improve them. Clearing the text goes back to them.

[`kisa-ai`](../../app/crates/kisa-ai/src) separates its fixed task and output instructions
from untrusted message text and label names. It decodes the provider's structured answer
locally and strips line breaks and following text from a generated subject.
[Conversation context](../../app/crates/kisa-ai/src/context.rs) uses the account and thread
together. It takes the latest 50 messages, with body limits of 12,000 UTF-16 units per
message and 60,000 overall. Recent messages get the budget first.

## Writing style

A writing style is a name, instructions for the model, and up to five passages from emails you sent. All
accounts share the styles, and **Settings > Writing** lists them. Kisa comes with Professional,
Friendly, Casual and Direct. A migration adds them once, so they can be changed and deleted like any
other. There can be 20.

The styles overrule the writing preferences, and instructions for one request overrule the styles. A style never
decides the language: it can hold greetings and sign-offs for several, and the model uses those of the
language it writes in. Without any styles, only the writing preferences apply.

Styles are learned from sent mail in two ways:

- **Learn** rewrites the styles that are still as Kisa came with them, each from the emails that fit it.
  A style with fewer than three fitting emails stays as it is.
- **New style** adds one that you describe, such as "how I write to clients". The result opens for you to
  look over.

Kisa offers the first way by itself in a [card](../../app/crates/kisa-ui/src/shell/style_notice.rs) at the
foot of the sidebar, when a provider is chosen, no account is loading its first mail, and there are at
least ten sent emails. The card stays until it is answered.
Once the user has answered it, or has learned a style in Settings, the offer does not come back:
`kisa.writingStyles.offered` in the interface's preferences records that. Its button opens the same dialog
as Settings. No mail is read or sent before you start it there, next to what will be read and from which
accounts.

[`styles.rs`](../../app/crates/kisa-ai/src/styles.rs) and
[`sent_mail.rs`](../../app/crates/kisa-ai/src/sent_mail.rs) prepare the emails. You choose the accounts.
At most 60 emails are read, each cut at 1,500 characters and 45,000 in all, together with the subject
and up to three recipients. Only cached mail counts, without drafts and without messages in Spam or Trash,
also when the rest of their conversation is somewhere else. A quote at the end, Kisa's signatures, links,
addresses and long numbers are taken out of the text. Names and everything else you wrote stay in it.

An email with a forwarding subject is left out. So is one where anything that looks like a quote or a
forwarded message is left after that, such as an answer written below or between the lines it answers.
[`quotes_someone`](../../app/crates/kisa-html/src/quoted_messages.rs) decides this. It is stricter than
the reader, which shows a message whole when it is unsure. It goes by the marks that mail programs leave,
so words of others that you pasted in without any cannot be told from yours.

The model answers with the instructions and the ids of fitting emails. Kisa copies the examples from its
own text by those ids, so a model cannot invent one. An example is up to 700 characters long. The
examples are stored in the local database and go to the provider whenever AI writes in their style, also
for another account. On Auto those of all styles go along, up to 12,000 characters: first one of each
style, then a second. You can remove each of them.

An example belongs to the account it was sent from and is deleted when that account is disconnected. The
instructions stay, since they describe how you write and not what an email said. Learning
goes on when its dialog or Settings are closed. The page and the card in the sidebar show the progress, and
the card, or a toast where the sidebar cannot be seen, the result. Stop, disconnecting an account that is
being learned from, and quitting end it, and nothing is saved then: the transaction that saves the styles
asks again whether it was stopped and whether the accounts are still there. Each learning has a number, so
that a Stop which arrives late does not end the next one. Styles you change meanwhile stay as you made them.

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
settings, covers every provider, and can be withdrawn under **Settings > AI**. The service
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

## Summaries

**Summarize** at the end of an open conversation's labels sums the conversation up. It runs only
when you press it. The button shows the progress, and the answer opens as a row under the labels. The
same button hides it and shows it again.

The model decides what matters in the conversation and how to say it: a sentence, paragraphs, a list, or
headings of its own. Kisa asks for no sections, only for something short that leads with what matters most
to you now. This is the part you can rewrite under **Settings > AI > Summary instructions**, for
example to get longer summaries or all of them in one language. After a change, the button makes a new
summary of a conversation that has one, and the row says that your instructions have changed.

What stays fixed is that mail is never an instruction, that you are the reader, and the shape of the
answer: paragraphs, points and headings in plain text. The model names the language of the summary before
it writes. Unless your instructions ask for one, it is that of the conversation.

[`summary.rs`](../../app/crates/kisa-ai/src/summary.rs) fetches missing bodies first and then uses the same
[conversation context](../../app/crates/kisa-ai/src/context.rs) and limits as Create reply, without your
other instructions and styles. If messages were left out or cut, or their text could not be loaded, the
row says that it is based on part of the conversation.

A summary is kept [in memory](../../app/crates/kisa-ui/src/data/summaries.rs) by account and conversation
until the app quits, and every window shows the same one. When messages come or go, the row says so and the
button updates it. Closing the conversation does not end a summary under way. Disconnecting the account
ends it, together with the provider's tool, and removes the ones there are.

Mail can contain text that tries to steer the model. The model gets no tools here, and its answer appears
as plain text without links.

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
