# Hotkeys

## Customize shortcuts

Press `?` in the mailbox to open **Settings → Shortcuts** with the filter focused. Search by action, group or shortcut. A single key is an exact match, so `S` finds Toggle star and `Shift+S` finds Sent. Modifier order is flexible. With one result, press Enter to edit it. The **All shortcuts** menu narrows the list to a section, **Customized** or **Unassigned**. Escape clears a nonempty filter, then closes Settings. You can also find an action in the main Settings search and press Enter to focus its shortcut row.

- Select an action and press the keys together in the field you want to change. **Add shortcut** gives the same action another way to run. Each action can have up to four shortcuts.
- **Unassign** or the remove button clears a key. Removing the last one leaves the action without a shortcut. **Reset to default** restores that action's original keys.
- Choose **Save** to apply your changes. Escape or **Cancel** leaves them untouched. **Reset all** asks for confirmation and restores every default, including actions hidden by the filter.
- If another action could use the key at the same time, Kisa names it and offers **Reassign**. This removes just that key from the other action. Different views can share keys. For example, changing Archive in the mailbox leaves the conversation's Archive shortcut alone.

Plain letters work outside text fields. When assigning a new key for composing, include Command or Control on macOS, or Ctrl on Windows and Linux. The recorder keeps Tab for moving between controls and Escape for cancelling. Some shortcuts belong to the operating system, editor or focused control. For example, the arrows still move within a focused mail grid even if you remove them from the mailbox commands.

## How it works

The renderer's `@/hotkeys` module supplies typed commands to ui-sdk's shared `shortcuts` dispatcher. Features register their callbacks with `useAppCommand`. The command registry and the user's overrides together drive keyboard behavior, labels, visual hints and ARIA metadata.

```text
defaults + local overrides ──> effective bindings ──> useAppCommand ──> ui-sdk shortcuts
                                      │                   ▲
                                      ├──> HotkeyHint     │
                                      └──> ARIA labels    active layer
```

`preferences.ts` stores only changed bindings in `localStorage` under `kisa.shortcuts.v1`, keyed by command ID. An absent entry uses the current platform’s defaults. `defaultBindings` resolves the Mac alternatives for Forward, Bcc and Trash before rendering hints, editing, resetting or checking conflicts. An empty array means the user unassigned the action. Settings are shared by all accounts on this device. The setting contains no addresses or mail data. Account commands refer to positions in the sidebar.

Saving writes one snapshot for the whole change, including reassigned keys. If storage fails, the editor stays open and the active bindings stay unchanged. ui-sdk's `createLocalStorage` reports successful writes to the current window and follows storage events from other windows. Each command subscribes to its own bindings and updates its registration when they change.

## Ownership

`main/app/application-menu.ts` keeps native editing, zoom and window controls. It omits Electron’s Reload and Force Reload items so `Mod+R` and `Mod+Shift+R` reach the renderer in development and packaged builds. The renderer owns the reply commands and their remapping. `F12` toggles developer tools in development.

The hotkey module owns commands that apply to an application screen or interaction mode:

- App navigation, search, templates, Scheduled, and message composition
- Mailbox focus and multi-selection, thread opening, read-state toggling, archiving, starring, reporting spam, and trashing
- Closing the active thread and acting on the conversation being read
- Selecting messages within a conversation and replying to or forwarding the selected message
- Selecting the composer account, attaching files, stashing a draft, and sending a message
- Creating, searching, and explicitly saving templates

Focused widgets retain their native keyboard behavior. `Tab` visits every control, buttons included, even where macOS's Keyboard navigation setting is off. In a dialog's row of buttons and in the selection bar, each button is a Tab stop and the Left and Right arrows move between them as well. Recipient suggestions, the search bar, dialogs, and the rich-text editor continue to own keys such as arrows, Enter, Escape, and editing shortcuts while focused. The sidebar's resize handle takes the Left and Right arrows, Home, and End while focused to resize the sidebar, and Escape while it is dragged to put the width back; no application command binds them. Each account's icon in the sidebar is a reorder handle: while focused, Space or Enter picks the account up, and while it is held the arrow keys, Home, and End move it, Space or Enter drops it, and Escape or Tab puts it back. The search bar and the stash and variable pickers close on the first `Escape`, even with text typed, rather than clearing their search first. The notifications region takes `F6`, ui-sdk's key for moving focus to the newest toast and back, so the keyboard reaches a toast's Undo button; Escape on a focused toast dismisses only that toast. No application command binds `F6`.

Application renderer code should not register keys through ui-sdk outside `@/hotkeys`: no `registerShortcut` or `useShortcut`, and no `shortcut` prop on a ui-sdk trigger.

## Command registry

`commands.ts` defines every application command with:

- Zero or more platform-neutral default bindings
- A user-facing label
- Its interaction scope
- Whether it works inside text inputs
- Whether holding the key may repeat the command

Callers register a command with its callback:

```tsx
useAppCommand("mailbox.nextThread", () => moveSelection(1), {
  enabled: threads.length > 0,
});
```

The hook registers each effective binding while the command's scope is active and `enabled` is true, and unregisters it otherwise. It intentionally exposes only `enabled`, an optional element target, and an optional layer; callers cannot override registry policy. Without a target, a command takes key presses anywhere in the window. A target limits it to key presses while focus is inside that element, so a present but unset target takes none. A layer is an element inside a ui-sdk popup that the command belongs to: ui-sdk then runs it while that popup is open, where a modal would pause a page command. Settings' search shortcut is the one command that uses it.

ui-sdk runs a shortcut after the focused element's own key handlers, and calls `preventDefault()` but not `stopPropagation()` when it runs one. Every command skips a key that a focused widget already handled with `preventDefault()`, such as Escape closing the editor's slash menu or a recipient field's suggestions. While a ui-sdk modal is open (a Dialog or AlertDialog), ui-sdk pauses every command too, including under modals that register no Kisa layer, such as Pick date and time, the template variable picker, Settings, and the dialogs Settings opens. An open menu or popover takes Escape before any command: Escape closes it, and no command runs. A tooltip doesn't: Kisa's tooltips open as soon as the pointer rests on a button, so Escape closes a visible tooltip and still reaches the command, such as closing the conversation or clearing the selection.

`input: "allow"` permits Escape and shortcuts with Command or Control in text fields and the rich-text editor. Adding a bare `C` for New email still leaves `C` available for typing. `input: "ignore"` commands don't: a text field or contenteditable keeps every key, chords included, and a focused control keeps the plain keys it handles itself, after the WAI-ARIA keyboard patterns: Enter on a button or link, and the vertical arrows and typeahead letters in a menu, listbox, combobox, or tree. `@/hotkeys` registers `ignore` commands with ui-sdk's `allowInInput: "modifier"` and checks the focused element itself, because ui-sdk's `false` counts read-only fields as text fields and doesn't know which plain keys a focused control handles; that check is what leaves `Mod+Z` to native text undo.

`once` and `ignore-key-repeat` run once for each distinct keydown, without depending on a later keyup, and ignore the operating system's repeats while the key is held, as ui-sdk's shortcuts do by default. They behave the same; `once` marks one-way commands. A press that activates another command, such as `Escape` closing a thread, doesn't hand that command the held key's repeats. `allow` runs on every repeat, for moving through lists.

Dynamic lists use the renderless `AppCommand` component, which delegates to the same hook without calling hooks inside a loop.

## Default shortcuts

`Mod` means Command on macOS and Ctrl on Windows and Linux. These are the defaults for common tasks. Settings shows all 121 commands and the current keys. Use the right hand to move with `J` and `K`, open with `L`, and return with `H`. `X`, `S`, `E`, `R`, `A` and `F` let the left hand act on the current selection. Sending and reporting spam require a modifier by default. Delete moves a message to Trash. In Spam or Trash it asks for confirmation before deleting permanently.

| Where | Keys | Action |
| --- | --- | --- |
| Navigation | `C` or `Mod+N`, `/` or `Mod+K` | Compose a new email, search mail |
| Navigation | `I`, `U`, `*`, `Shift+S`, `!`, `T` | Inbox, unread filter, Starred, Sent, Spam, Trash |
| Navigation | `Mod+Z` or `Z` | Undo the last mail action while Undo is available |
| Accounts | `Alt+ArrowDown`, `Alt+ArrowUp` | Next or previous account, including All accounts |
| Mailbox and Scheduled | `J` or `↓`, `K` or `↑`, `L` or `Enter` or `O` | Next row, previous row, open the row |
| Mailbox and conversation | `Mod+Enter` | Open in a separate window |
| Mailbox | `X`, `Mod+A`, `H` or `Escape` | Check one conversation, select all loaded conversations, clear selection |
| Mailbox or conversation | `S` or `Mod+Shift+L`, `M` or `Mod+Shift+U` | Toggle star, toggle read status |
| Mailbox or conversation | `E`, `Mod+L`, `Mod+Shift+J` | Archive, manage labels, report spam |
| Mailbox or conversation | `Delete` or `Mod+D`, also `⌫` on Mac | Move to Trash or ask to delete permanently |
| Mailbox, search results or Scheduled | `F5` | Reload the local list or retry a failed page |
| Search results | `Mod+Shift+K` | Clear the search and return to the underlying mailbox |
| Mailbox or conversation | `Shift+I`, `Shift+U`, `Shift+N` | Mark read, mark unread, mark as not spam |
| Main reader | `Shift+J`, `Shift+K` | Next or previous conversation in list order |
| Conversation | `J`, `↓` or `N` | Next message |
| Conversation | `K`, `↑` or `P` | Previous message |
| Conversation | `L` or `O`, `Shift+O`, `H` or `Escape` | Toggle one message, toggle all messages, close conversation |
| Conversation | `R` or `Mod+R` | Reply |
| Conversation | `A`, `Shift+R` or `Mod+Shift+R` | Reply all |
| Conversation | `F` or `Mod+Shift+F`, also `⌘J` on Mac or `Ctrl+F` on Windows and Linux | Forward |
| New email, reply or forward | `Mod+Enter`, `Mod+Shift+A` | Send now, attach files |
| Expanded message | `Mod+Shift+C`, `Shift+D` | Copy the message body, toggle original colors when available |
| Writing or editing a template | `Mod+L`, `Mod+Shift+C` or `Mod+Shift+L` | Focus To, focus Cc |
| Writing or editing a template | `Mod+Shift+H`, also `⌥⌘B` on Mac | Focus Bcc |
| Writing or editing a template | `Mod+J`, `Mod+Shift+M` | Focus the subject where available, focus the message body |
| New email | `Mod+Shift+P` | Open Stash without stashing the current draft |
| Reply or forward | `Mod+Shift+X` | Ask to discard the open or saved draft |
| Templates | `Mod+D` | Ask to delete the saved template |

Add account, Clear selected send time and Categorize with AI start unassigned. Assign them in Shortcuts if you use them. Clearing a selected time only changes a new draft. Categorization uses the configured provider and is available under the same conditions as the button.

Account commands follow sidebar order. `Mod+1` opens All accounts and `Mod+2` through `Mod+9` open the first eight accounts. The composer picks its From account with the same `Mod+2` through `Mod+9`. It leaves `Mod+1` free because mail is never sent from All accounts. Both sets of shortcuts work inside text fields and can be changed independently. Filter by `account 1` to see both actions for the first account or by `Mod+1` to find the shortcut itself. The previous and next account commands cycle through every account in sidebar order, including accounts beyond the numbered shortcuts. They wrap through All accounts. In the composer, use the From picker for additional accounts.

In the new-email composer, `Mod+S` stashes a non-empty draft, resets the form, and keeps the composer open. On a blank form, it opens the stash picker when saved stashes are available. The command can be pressed again without releasing `Mod`, while operating-system key repeat from holding `S` is ignored. The same command definition drives the Stash button hint and ARIA metadata.

`U` toggles the unread-only mailbox filter, the same as the toggle beside sidebar search; the shell registers it, so from a workspace it also returns to the mailbox. The filter is remembered: switching accounts or mailboxes and restarting keep it until it is toggled off. `Shift+S` toggles Sent, `!` toggles Spam, and `T` toggles Trash. These keys open folders without moving any messages. These shortcuts act on the current account scope. In the sidebar, All accounts opens the combined Inbox and has no rows of its own, so in that scope these shortcuts are the way to its Sent, Spam, and Trash; each account opens its Inbox and discloses its own Starred, Sent, Spam, and Trash rows. `*` toggles Starred in the same scope. `I` opens that scope’s Inbox, clearing an active search. The `is:starred` search also works across accounts. The hints and `aria-keyshortcuts` for these shortcuts sit only on the current scope's rows, the rows the shortcuts open, when those rows are shown. Rows and shortcuts share one resolver: choosing the mailbox or label and scope already on screen returns to that scope's Inbox, while choosing it from another scope or from a workspace such as Templates opens it. Labels have no shortcuts of their own; they are sidebar places like any other, and Go back and Go forward step through them. `Mod+1` through `Mod+9` open the matching scope's Inbox, the same as choosing its account row.

`Mod+\` shows or hides the main window's sidebar. It works inside text fields and the rich-text editor, which leave `Mod+B` to bold. The shell, not the sidebar, registers every navigation command the sidebar advertises, so the shortcuts keep working while the sidebar is hidden. `Mod+K` opens the search command bar from anywhere, without revealing a hidden sidebar; showing all results reveals it, and hiding the sidebar ends the results in the list. `Mod+[` and `Mod+]` go back and forward through the sidebar places visited, the same as the arrows beside the app name. They are ignored in text fields and the rich-text editor, and they are inactive while the composer or the search bar is open.

`Mod+Z` or `Z` runs the latest mail Undo while its notification is available. That lasts eight seconds, or for a sent message as long as Undo send holds it. The command ignores text inputs and rich-text editors, where native editing history continues to own the same shortcut.

`J` and `K` move focus through the [mailbox grid](mail-list.md). `L` and `O` open the current row. `Enter` and `Space` activate a focused control. `Tab` and `Shift+Tab` keep their usual behavior and can leave the grid. Inside the list the grid handles the vertical arrows itself, as `@/hotkeys` leaves them to any grid, so one press moves one row; outside it they are the same commands as `J` and `K`. `ArrowRight` and `ArrowLeft` move between the controls in a row. From the conversation, Left reaches Copy code when available and Right reaches the quick actions. These directions swap in right-to-left layouts. When the focused conversation leaves the list, such as when `E` archives it or `Mod+D` trashes it, focus moves to the row that takes its place, or to the row before it at the end of the list, so `E`, `Mod+D` and `Mod+Shift+U` can work down a mailbox. `X` adds or removes the focused conversation from the bulk selection. A revealed row checkbox provides the same action with the mouse, or with `Space` while it has focus. While conversations are checked, a click on a row adds or removes it, and `Enter` opens nothing. Pressing and dragging anywhere across a conversation row paints that row's checked or unchecked state across every row crossed; reversing the drag restores the rows crossed on the way back. A 15-pixel movement tolerance keeps ordinary clicks opening the conversation; pressing a row's checkbox paints at once. `H` or `Escape` clears both bulk selection and mailbox focus, and moves focus from a row to the list itself. While a conversation is open over the mailbox, the list is inert, so the conversation's own arrow keys and `Enter` reach it.

`Mod+Shift+S` toggles the Scheduled workspace while its sidebar row is shown and focus is outside text fields. The rich-text editor keeps that key for strikethrough. `F5` reloads the local schedule. Use `J` or `ArrowDown` for the next scheduled email and `K` or `ArrowUp` for the previous one. `L`, `Enter` or `O` opens the focused email for editing. `Mod+S` cancels the focused schedule and moves its draft to Stash, matching the composer's stash/save shortcut. `Mod+D` opens the permanent-discard confirmation, matching the mailbox destructive-action shortcut. Only the focused row shows and responds to those shortcuts. They become unavailable while the message is being sent. A fresh move starts from the first or last visible row. Ordinary moves center smoothly, while rapid repeated moves switch to instant scrolling to stay responsive. Scheduled is the same grid as the mailbox, so the arrow keys inside it, `ArrowRight` to the row's Cancel schedule and Discard and `ArrowLeft` back, and `Space` on a row behave as they do there. `H` or `Escape` clears the active row, collapses its quick actions, and returns focus to the Scheduled list. Scheduled does not register `X` or render selection checkboxes.

While the search command bar is open, its `search` layer silences every application command. The arrow keys move through its suggestions and `Enter` chooses one. Show all results comes first, so `Enter` after typing fills the mailbox list, while a filter being typed puts its completions first so `Enter` adds the pill. Once results fill the mailbox list, the ordinary mailbox bindings move through them, and `Enter` opens the selected conversation.

When conversations are checked, `M` or `Mod+Shift+U` toggles the full selection. If every selected conversation is read, it marks them all unread. Otherwise, it marks them all read. `Delete` or `Mod+D` moves the selection to Trash, or opens the permanent-delete confirmation in Spam and Trash. On a Mac, both `⌫` (Backspace) and `⌦` (forward Delete) work. On Windows and Linux, Backspace is unassigned. Without a bulk selection these commands continue to target the focused conversation. Mixed selections spanning ordinary and permanently deletable search results do not expose a destructive bulk action. These commands are not registered for hover-only quick actions.

`E` archives the focused conversation, or the checked ones that are in the Inbox, so Undo returns only what left it; it does nothing on a conversation outside the Inbox. `S` or `Mod+Shift+L` toggles the focused conversation's star. With multiple conversations selected, it stars all of them unless all are starred, in which case it removes the stars. `Mod+Shift+J`, Apple Mail's Junk, reports the focused conversation as spam, or a selection with none in Spam or Trash. Star and Report spam don't apply in Spam and Trash. The selection toolbar offers the same three, with their keys in their tooltips.

`Mod+A` selects the conversations loaded in the current mailbox or search, up to 5,000. A larger list asks the reader to narrow it first. New arrivals stay unchecked. `Shift+I` and `Shift+U` set a specific read state for the selection, the focused row or the open conversation. The bulk action skips conversations already in that state. `Shift+N` restores spam to the Inbox when every target is in Spam. Undo moves those conversations back to Spam. `Mod+L` opens the selection bar’s label dropdown while a bulk selection exists. The dropdown groups selected conversations by account because Gmail label ids are account-owned; toggling a label only changes selected conversations in that account group.

`Mod+Enter` opens a focused mailbox row directly in a separate window when no rows are checked. While reading a conversation in the main window, `Mod+Enter` opens it in a thread window and closes the inline conversation. The command is disabled inside the resulting thread window because it is already popped out. Once a thread composer is open, its higher-priority layer owns `Mod+Enter` for sending instead.

While reading a conversation, `E` archives it and closes it, as its Archive button does; once a message someone else sent has left the Inbox, the button reads Move to Inbox and `E` brings the conversation back instead, leaving it open. `S` or `Mod+Shift+L` toggles its star, and `Mod+Shift+J` reports it as spam and closes it, offered only while the conversation holds a message someone else sent. While reading a conversation, `Mod+L` scrolls the label row into view and opens its picker. `M` or `Mod+Shift+U` toggles read status. `Delete` and `Mod+D` follow the same Trash rules as in the mailbox.

Within a conversation, `J`, `ArrowDown` or `N` selects and opens the next newer message. `K`, `ArrowUp` or `P` selects and opens the previous older message. Navigation stops at the thread edges and leaves the other messages open or closed as they were. `L` or `O` toggles the selected message. `Shift+O` expands all messages, or collapses all when every message is open, keeping the selection. Copy and original colors follow the selected, expanded message. The copy command uses the same content as the Copy message body button. Original colors are available only in dark mode on messages with a color choice.

In the main reader `Shift+J` and `Shift+K` follow the underlying mailbox or search results in order, even when reading removes the current row from an unread-only list. They stop at the edge of the loaded list. Separate windows have no underlying list. `H` or `Escape` closes the reader. The main window returns keyboard focus to the current row when available, unless another control already has focus. Plain `Tab` remains native so headers, links, attachments, and footer actions stay keyboard-accessible.

`R` or `Mod+R` replies to the selected message. `A`, `Shift+R` or `Mod+Shift+R` replies to everyone on it. `F` or `Mod+Shift+F` forwards it. Reply all is available only when the selected message has at least two distinct non-self reply targets across its sender, To, and Cc fields. Bcc recipients never count toward reply all. A draft captures that message as its immutable target. When a saved draft is resumed, its target becomes the selected message again. The footer buttons derive their shortcut labels and ARIA metadata from these commands.

`C` or `Mod+N` opens the new-email page, `/compose`, with its title and its Stash, stash picker, Send, and Schedule actions in the content titlebar. `Escape` closes it and returns to the view it was opened over: a non-empty draft goes to the stash first, as it does when any other navigation leaves the page. `Mod+D` discards it instead, confirming first when it has content, matching the destructive shortcut in the mailbox and Scheduled. In the stash picker, `Mod+D` instead discards the highlighted stash, after the same confirmation as its Discard button; the picker handles the key, so the draft on the page stays. The picker's footer shows the key, and the search field is described by it. Its Discard buttons stay out of the Tab order, for the pointer and agents. Escape in a menu or picker portaled out of the composer closes only that popup. While the composer is open, its layer keeps app shortcuts off, so `Mod+2` through `Mod+9` choose the From account rather than opening an account.

`Mod+Shift+A` opens the attachment picker while composing a new email, reply, reply-all, or forward. Focusing Cc or Bcc reveals a hidden field. Clicking Cc or Bcc can hide an empty field. When an address is incomplete the field stays visible, and sending stays disabled until it is corrected or cleared. `Mod+Shift+C` and `Mod+Shift+L` focus Cc. `Mod+Shift+H` and, on Mac, `⌥⌘B` focus Bcc. `Mod+Shift+B` stays available for blockquotes. New mail, replies and templates can each use different keys for the same fields.

In the new-email composer, `Mod+Shift+Enter` opens Schedule send. Once a delivery time is selected, the same command schedules or reschedules the email. `Mod+Enter` remains Send now. While editing an existing scheduled email, which opens as a page over Scheduled with the `composer` layer above the `scheduled` one, `Mod+D` opens its permanent-discard confirmation and `Mod+S` saves changed content without closing the editor; the list's Cancel schedule and Discard bindings stay inactive until `Escape` returns to it.

`Mod+Shift+E` cleans up the current new-email draft using the provider and model shown in the Clean button tooltip. The command remains available while focus is in the subject or message editor and is disabled for an empty draft or while another compose action is running.

`Mod+Shift+S` and `Mod+Shift+T` toggle Scheduled and Templates. Pressing the active workspace's shortcut, or choosing its sidebar row again, restores the previous view. `Mod+,` opens Settings, a modal dialog over the window, like the sidebar's Settings button. It only opens: ui-sdk pauses every application command while a modal is open, `Mod+,` included, so Escape or the dialog's Close button closes it, and focus returns to where it was. A toggle would need the command registered with a `layer` inside the dialog, as Settings' search is, not a key handler on its content. Inside Settings, `/` or `?` moves focus to Settings search when focus is outside a text field. Each symbol matches the character typed, including on layouts that require Shift for `/`. A dialog Settings opens, such as Reply instructions, keeps `/` to itself. In the search, the arrow keys move through the results, Enter leads to the highlighted one, and Escape clears the search, then closes Settings once it is empty. The Scheduled command is registered only while scheduled mail exists or the workspace is already open. In the Templates workspace, `Mod+Shift+N` creates a template, `Mod+F` focuses template search, and `Mod+S` explicitly saves the active template. `Mod+Shift+]` and `Mod+Shift+[` select the next and previous filtered template, stopping at the list edges. The modified bracket pair remains available inside form fields and the rich-text editor without taking over ordinary `Tab` navigation or the operating system's app switcher.

### Reading HTML messages

Key events inside an HTML message stay in its sandboxed document. `message-frame.ts` tracks the one focused reader document. `useAppCommand` registers active app and conversation shortcuts with ui-sdk in that document and removes them on blur, replacement or unmount. Only trusted presses on message text or links qualify. Form fields, editable content, link activation and text selection retain their usual behavior. Composer commands including Send, popup commands and commands bound to a specific control stay in the application document. No message content is passed to the shortcut system.

## Interaction layers

Mounted features declare their active layer with `useHotkeyLayer`:

```tsx
useHotkeyLayer("composer", isOpen);
```

The provider stores each declaration under a unique token. The highest-priority, most recently activated registration becomes the top layer.

| Top layer         | Active scopes                      |
| ----------------- | ---------------------------------- |
| None              | `always`, `app`                    |
| `mailbox`         | `always`, `app`, `mailbox`         |
| `scheduled`       | `always`, `app`, `scheduled`       |
| `thread`          | `always`, `app`, `thread`          |
| `thread-composer` | `always`, `app`, `thread-composer` |
| `templates`       | `always`, `app`, `templates`       |
| `composer`        | `always`, `composer`               |
| `search`          | `always`, `search`                 |
| `settings`        | `always`, `settings`               |
| `blocking`        | `always`                           |

The composer, the open search bar, and the open Settings dialog suppress every underlying application command. Settings ranks above the composer because it can open over a new email. Closing the search bar or removing an overlay registration restores the layer beneath it, so only the top interaction handles overlapping keys such as Escape.

The inline thread composer uses the intermediate `thread-composer` layer. It suppresses thread navigation and message actions while keeping app commands available. A new-message composer or focused inline search field supersedes it.

Blocking operations, such as database import, and app-wide confirmation dialogs activate the highest-priority `blocking` layer. It suspends every product command while the modal owns the window; only commands in the reserved `always` scope remain active. No command uses `always` today; one would also need a ui-sdk `layer` to run while a ui-sdk modal is open.

The fixed priorities are:

```ts
const LAYER_PRIORITY = {
  blocking: 1000,
  settings: 200,
  composer: 100,
  search: 100,
  thread: 20,
  "thread-composer": 50,
  mailbox: 10,
  scheduled: 10,
  templates: 10,
} as const;
```

Equal-priority layers use activation order.

## Display and accessibility

Holding `Mod` by itself (`⌘` on macOS, `Ctrl` on Windows and Linux) for 400 milliseconds reveals each sidebar row's first shortcut starting with `Mod`, if any, in place of the row's trailing chevron or count; releasing `Mod` hides them. Plain-key shortcuts such as `I` stay in tooltips, because a hint read under a held `Mod` is pressed with it, and `Mod+I` belongs to the editor. Pressing another key first cancels the reveal, so ordinary chords such as `Mod+C` never flash it. Once shown, the hints stay while `Mod` is held, so `Mod+2` then `Mod+3` can hop between accounts under one hold. They show only while the `app` scope is active, because the composer and other higher layers give the same keys other meanings. `useHotkeyHintsRevealed` follows the keys held in the window from its own `keydown` and `keyup` listeners, which run only while something reads the hints and forget every key when the window loses focus or is hidden; macOS sends no `keyup` for a key released while `⌘` is down, so releasing `⌘` forgets the others. It reads them through a primitive snapshot, so typing elsewhere re-renders nothing; the sidebar marks itself with `data-hotkey-hints`, and its rows swap their trailing content for the hint in CSS. Icon-only buttons, such as New email, the Unread filter, Settings, and Templates, keep their shortcuts in tooltips.

`HotkeyHint` and `useHotkey` format bindings with ui-sdk's `formatShortcut`: symbols such as `⇧⌘U`, `⌘↩`, and `⎋` on Apple platforms, with `⇧` before `⌘` as macOS menus list them, and names such as `Ctrl+Shift+U` and `Esc` on Windows and Linux. ui-sdk wraps each in invisible left-to-right isolate characters so a right-to-left layout keeps the order. The hook's `aria` property uses ui-sdk's `ariaKeyshortcuts`, which resolves the registry's `Mod` notation to the ARIA modifier names `Meta` or `Control`. Both read the platform from ui-sdk, which tests set with `setPlatform` from `@ui-sdk/core/testing`.

Compact controls show the first shortcut. Tooltips wrap long lists of alternatives between keycaps. Accessibility metadata includes every assigned key. Unassigned actions keep their accessible names and omit shortcut hints. Buttons and tooltips should derive labels and shortcut metadata from the registry.

```tsx
const search = useHotkey("app.searchMail");

return (
  <Button
    aria-keyshortcuts={search.aria}
    aria-label={search.label}
    title={search.title()}
  >
    <HotkeyHint command="app.searchMail" />
  </Button>
);
```

## Composer integration

`MailComposer` owns the shared mail-editor surface: AI actions, draft history, the attachment picker and list, and their command registration. New-message and thread composers configure those optional parts while retaining only their distinct account, subject, context, and footer chrome.

The formatting toolbar under the editor and the draft-history strip above it are one tab stop each: the Left and Right arrows, Home, and End move between their buttons, and Enter or Space presses one. A draft version is chosen by that press, not by the arrows, because choosing one rewrites the draft. In a recipient field, suggestions match loosely: a prefix of the address or its owner's name ranks first, then a word inside either, then the text anywhere, then only its letters in order, so `dt@` finds `dana.t@example.com`; within each rank, addresses mailed more often come first. The highlighted suggestion is shown dimmed after the typed text, with a Tab key cap, and Tab or a click on it in the list takes it. When what was typed is already a whole address with a domain that the suggestion does not merely complete, no suggestion is shown there: Enter adds what was typed, and Tab leaves the field, adding it too, so `ann@corp.com` never becomes `joann@corp.com` unasked. Otherwise Enter also takes the highlighted suggestion. Without a suggestion, Enter, a comma, a semicolon, or a space adds what was typed, and Enter never submits the form around it. Escape closes the suggestions and keeps what was typed; the next Escape reaches the composer.

In the new-email Body, `/` at the start of a paragraph or after a space or line break opens the template menu. The arrows move through it, Enter or Tab inserts, and Escape closes only the menu and dismisses that `/`, so typing on after it keeps the menu closed. Unlike other popups, the template menu doesn't take Escape before the commands: its layer sees the key only after `@/hotkeys` does. So the editor closes the menu from its own key handling and marks the key handled, which every command skips.

ProseMirror consumes Enter and Escape even if a keymap has no use for them. The high-priority `EmailComposer` plugin passes active application shortcuts on these keys through to ui-sdk. An open trigger menu gets first refusal on Escape. Send and Schedule use their current bindings even in an editor mounted before the change. A disabled delivery shortcut cannot insert a stray line break. The new-email form prevents implicit submission, so unassigning Send also removes keyboard delivery from the subject field.

In recipient fields, the current Send or Schedule shortcut first commits the visible suggestion or the typed address. A typed recipient must be a complete address or a name followed by an address in angle brackets. An invalid pending address blocks delivery even after focus moves to the body. New email and replies use their own Send bindings.

The Close draft button and its default `Escape` shortcut keep a resumable reply or forward. Discard and `Mod+Shift+X` both ask for confirmation, with Keep draft focused. This applies to the saved draft as well as the open composer. In the new-email stash picker, removing the Discard shortcut makes each stash's discard button reachable with Tab. StarterKit keeps `Shift+Enter` for a hard break and `Mod+Shift+S` for strikethrough while editing a reply or template.

In a reply or reply-all composer, `Mod+Shift+G` opens the AI writing prompt while the editor is empty. Submitting the prompt generates a reply using the thread context. `Mod+Shift+E` cleans the current reply. Forward composers expose cleanup but not reply generation. Both commands work while focus is inside the rich-text editor and are disabled while another composer operation is running.

## Validation

Each binding becomes ui-sdk keys in one place, `toShortcutKeys`: `Mod+Shift+U` registers `mod+shift+u`. ui-sdk matches punctuation by the character typed, so a shifted bracket also registers the character Shift types on a US layout: `Mod+Shift+]` registers `mod+shift+]` and `mod+shift+}`. The pure registry validator resolves those keys for macOS, Windows, and Linux. It rejects bindings that press the same keys in scopes that can be active together, while allowing the same binding in mutually exclusive layers, and it rejects key sequences, which ui-sdk shortcuts don't support. ui-sdk also warns in development when two unguarded shortcuts share keys.

The recorder and stored preferences share `bindingsProblem` in `keymap.ts`. Effect Schema decodes the JSON record and checks each array separately so that one malformed entry leaves valid customizations intact. Unsupported keys, duplicate alternatives, invalid combinations and reserved editing shortcuts are rejected. Recording skips repeats, modifier-only presses and IME composition. On load, Kisa ignores malformed entries and unknown commands. It checks the complete set of overrides together so intentional swaps survive. If a changed default creates a collision, conflicting overrides fall back to their defaults until the map is unambiguous.

On development startup, the renderer checks the registry for invalid bindings and collisions. The mail tests exercise bulk actions through IPC, including the selection limit, account isolation and partial failures. Check key handling, focus and visual hints manually in demo mode.

Run the checks with:

```sh
bun run check
bun run test
```
