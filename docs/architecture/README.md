# Architecture

Start with the [app guide](../../app/README.md) for builds, platform differences, mailbox
compatibility and updates. The [kit guide](../../app/crates/kisa-kit/README.md) covers controls
and motion. The [UI guide](../../app/crates/kisa-ui/README.md) covers window state, rendering and events.

## From a window to the mailbox

A window asks [`KisaService`](../../app/crates/kisa-contracts/src/service.rs) for work.
[`kisa-services`](../../app/crates/kisa-services/src) connects those requests to the engine,
storage and operating system. Results return asynchronously. Account-scoped
[events](../../app/crates/kisa-contracts/src/events.rs) keep open windows in sync.
Account setup and attachment previews each have a smaller service of their own.

| Feature | What to look up |
| --- | --- |
| [Mail engine](mail-engine.md) | Sign-in, message identity, indexing, IMAP changes, search and SMTP |
| [Mail lists](mail-list.md) | Paging, selection, scrolling and optimistic changes |
| [Hotkeys](hotkeys.md) | Default shortcuts, customization, focus and conflicts |
| [Notifications](notifications.md) | Arrival eligibility, one-time codes and actions |
| [Attachments](attachment-handling.md) | Previews, downloads and authorization to send files |
| [Drafts and signatures](mail-drafts.md) | Stash, replies and edits across windows |
| [Templates](mail-templates.md) | Applying a template and resolving variables |
| [AI writing, categorization, search and questions](ai-writing.md) | What each provider receives, which labels it can apply, how it reads a search and how it looks through the mailbox |
| [Undo](undo.md) | Reversing changes and holding outgoing mail |
| [Scheduled mail](scheduled-mail.md) | Delivery, retries and recovery after interruption |
| [Demo mode](demo-mode.md) | Sample accounts, in-memory servers and profile isolation |

[Research](../research) records the evidence behind specific decisions at the time of each investigation.
