# Hotkeys

Press `?` in the mailbox or open **Settings → Shortcuts**. Search by action, group
or key. With one result, Enter opens its editor. Filter by **Customized** or
**Unassigned** to find changes and commands without a binding.

## Customize shortcuts

- Press a key combination in the field to record it. **Add shortcut** allows up to
  four bindings per action. **Unassign** removes a binding.
- **Save** applies the edit. If another action could use the same key at the same
  time, **Reassign** removes that binding from the other action. Mutually exclusive
  views can share keys.
- **Escape** or **Cancel** leaves the bindings alone. **Reset to default** restores
  one action. **Reset all** restores every action, including those outside the filter.

The keymap applies across accounts on this device. Account numbers follow sidebar
order. Hold `Mod` alone for 400 ms to reveal available sidebar shortcuts.

## Default shortcuts

`Mod` means Command on macOS and Ctrl on Windows and Linux.

| Where | Keys | Action |
| --- | --- | --- |
| Navigation | `C` or `Mod+N`, `/` or `Mod+K` | Compose a new email, search mail |
| Navigation | `I`, `U`, `*`, `Shift+S`, `!`, `T` | Inbox, unread filter, Starred, Sent, Spam, Trash |
| Navigation | `Mod+Z` or `Z` | Undo the last mail action while Undo is available |
| Navigation | `Mod+,`, `?` | Settings, Shortcuts |
| Navigation | `Mod+[`, `Mod+]`, `Mod+\` | Go back, go forward, toggle sidebar |
| Navigation | `Mod+Shift+S`, `Mod+Shift+T` | Toggle Scheduled when available, toggle Templates |
| Accounts | `Alt+ArrowDown`, `Alt+ArrowUp` | Next or previous account, including All accounts |
| Accounts | `Mod+1`, `Mod+2` through `Mod+9` | All Accounts, first eight accounts |
| Mailbox and Scheduled | `J` or `↓`, `K` or `↑`, `L` or `Enter` or `O` | Next row, previous row, open the row |
| Mailbox | `X`, `Mod+A`, `H` or `Escape` | Check one conversation, select all loaded conversations, clear selection |
| Mailbox or conversation | `S` or `Mod+Shift+L`, `M` or `Mod+Shift+U` | Toggle star, toggle read status |
| Mailbox or conversation | `E`, `Mod+L`, `Mod+Shift+J` | Archive (or move back to Inbox in the reader), manage labels, report spam |
| Mailbox or conversation | `Delete` or `Mod+D`, also `⌫` on Mac | Move to Trash or ask to delete permanently |
| Mailbox or conversation | `Shift+I`, `Shift+U`, `Shift+N` | Mark read, mark unread, mark as not spam |
| Mailbox and conversation | `Mod+Enter` | Open in a separate window |
| Mailbox, search results or Scheduled | `F5` | Reload the local list or retry a failed page |
| Search bar | `Mod+Enter` | Ask AI, once there are two or more words |
| Search results | `Mod+Shift+K` | Clear the search and return to the underlying mailbox |
| Main reader | `Shift+J`, `Shift+K` | Next or previous conversation in list order |
| Conversation | `J`, `↓` or `N` | Next message |
| Conversation | `K`, `↑` or `P` | Previous message |
| Conversation | `L` or `O`, `Shift+O`, `H` or `Escape` | Toggle one message, toggle all messages, close conversation |
| Conversation | `R` or `Mod+R` | Reply |
| Conversation | `A`, `Shift+R` or `Mod+Shift+R` | Reply all |
| Conversation | `F` or `Mod+Shift+F`, also `⌘J` on Mac or `Ctrl+F` on Windows and Linux | Forward |
| Expanded message | `Mod+Shift+C`, `Shift+D` | Copy the message body, toggle original colors when available |
| Writing or editing a template | `Mod+L`, `Mod+Shift+C` or `Mod+Shift+L` | Focus To, focus Cc |
| Writing or editing a template | `Mod+Shift+H`, also `⌥⌘B` on Mac | Focus Bcc |
| Writing or editing a template | `Mod+J`, `Mod+Shift+M` | Focus the subject where available, focus the message body |
| New email, reply or forward | `Mod+Enter`, `Mod+Shift+A` | Send or use the selected delivery time, attach files |
| New email, reply or forward | `Mod+Shift+E` | Clean the draft with AI |
| New email | `Mod+Shift+P` | Open Stash without stashing the current draft |
| New email | `Mod+2` through `Mod+9` | Select the sending account |
| New email | `Mod+S`, `Escape`, `Mod+D` | Stash or open Stash on a blank form, leave, discard |
| New email or scheduled editor | `Mod+Shift+Enter` | Pick a time, then schedule or reschedule |
| New email, reply or reply all | `Mod+Shift+G` | Open or close the AI writing panel. While it is open, `Mod+Enter` creates the text and does not send |
| Reply or forward | `Escape`, `Mod+Shift+X` | Close and keep the draft, ask to discard the draft |
| Scheduled list | `H` or `Escape` | Clear the active row |
| Scheduled list | `Mod+S`, `Mod+D` | Cancel schedule and keep the draft, discard permanently |
| Scheduled editor | `Mod+S`, `Mod+D`, `Escape` | Save changes, discard permanently, return to the list |
| Templates | `Mod+D` | Ask to delete the saved template |
| Templates | `Mod+Shift+N`, `Mod+F`, `Mod+S` | New template, search, save |
| Templates | `Mod+Shift+]`, `Mod+Shift+[` | Next or previous template |
| Settings | `/` or `?` | Focus Settings search outside a text field |

`Mod+Enter` follows the [primary button](../../app/crates/kisa-ui/src/compose/send.rs).
If you pick a future time, it schedules or reschedules the message. Clear the
selected time before sending a new message with the usual [Undo send delay](undo.md#undo-send).

**Clear selected send time**, **Add account**, **Categorize with AI** and **Summarize with AI** start
unassigned.

## Focus and command ownership

`Tab` and `Shift+Tab` move between controls, including buttons. Left and Right also
move between buttons in a dialog's action row and the selection bar. Focused controls
keep their own navigation and activation keys. A menu or picker can consume Escape
before it reaches the page. See [mail lists](mail-list.md) for row selection.

Product commands live in [`kisa-ui/src/hotkeys`](../../app/crates/kisa-ui/src/hotkeys).
Define names, default keys, scopes, text-field access and repeat behavior in
`commands.rs`. Use the same `enabled` and `run` paths for buttons, menus and keys.
Derive labels and hints from the active keymap. The [UI guide](../../app/crates/kisa-ui/README.md#shortcuts)
shows how to wire a command.

`top_layer` reads the current window state on each dispatch. `Scope::is_active`
decides which commands can run. `Scope::can_meet` uses that same rule for conflicts.

| Topmost view | Commands available |
| --- | --- |
| Mailbox, Scheduled, Templates, conversation or inline reply | That view and the app |
| New email, scheduled editor, search or Settings | That view only |
| Blocking dialog, setup or preview | The controls in that window or dialog |

A separate conversation window only inherits Undo from the app commands. A focused
message web view forwards unused keys to the reader and window. It cannot trigger
a reply composer's Send command. In text fields, only commands marked for text
input can use Escape or a Command or Control combination. Plain letters stay available
for typing. New composer shortcuts must include Command or Control on macOS, Ctrl
elsewhere.

`keymap.rs` stores only overrides under `kisa.shortcuts.v1`. A missing entry inherits
platform defaults. An empty list explicitly unassigns a command. Recording and loading
share validation in `keys.rs`. Equivalent presses such as `Shift+/` and `?` conflict.
Loading skips unknown commands and malformed entries, then removes conflicting
overrides until the remaining assignments are unambiguous.
