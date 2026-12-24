# Mail lists

The mailbox, search results and Scheduled share [row layout and scrolling](../../app/crates/kisa-ui/src/rows).
Each list owns its data and selection. A conversation key includes the account and
thread. A scheduled row uses the account and draft.

## Loading and scrolling

The [mailbox feed](../../app/crates/kisa-ui/src/mailbox/feed.rs) keeps pages by account
set, place and unread filter. Returning to a scope can show the previous rows while
the first page refreshes. [SQLite](../../app/crates/kisa-store/src/reads/page.rs) filters
before taking 50 rows, ordered by latest message time descending, then account and
thread ascending. All three values belong in the cursor, including in All Accounts.

Changes from the engine update cached rows. The UI overlays pending actions when
building the visible list so a failure can reveal the original row. Search, open
conversations and counts use the same pending changes. See [Undo](undo.md) for partial failures.

Layout computes row positions when the list changes. Each frame draws the visible
rows and up to eight extra on either side. The scroller compensates for changes above
the viewport and remembers the position when the user leaves. Moving rapidly with
the keyboard skips smooth scrolling. Near the end, the list requests another page.
`F5` reloads the list or retries a failed page.

## Focus and selection

- `J` and `K` move the current row. When it leaves, the next row takes its place,
  or the previous one at the end. `L`, `Enter` or `O` opens a row. In the main reader,
  `Shift+J` and `Shift+K` follow the list's conversation order.
- `X` or the checkbox toggles a conversation. Dragging applies the first row's new
  state across the range. Reversing the drag restores the rows left behind.
- When rows are checked, a click changes the selection and the open command is
  disabled. `Mod+A` selects loaded conversations up to 5,000. New arrivals stay
  unchecked. `H` or `Escape` clears the selection and current row.
- [Scheduled](scheduled-mail.md) has a current row and no bulk selection.

[Mailbox commands](../../app/crates/kisa-ui/src/mailbox/commands.rs) act on checked
rows or, when none are checked, the current row. Archive affects Inbox conversations
only. A selection mixing Trash and permanent deletion offers neither action.
Label changes target the selected conversations in the label's account.
The [shortcut reference](hotkeys.md) lists the defaults.
