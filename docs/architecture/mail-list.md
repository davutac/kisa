# Mail lists

The mailbox thread list, search results, and the Scheduled list are one Kisa primitive, `mail-list` in `renderer/src/primitives/mail-list.ts`, built from ui-sdk behaviors and rendered by `MailListRoot` in `mail-list-root.tsx`. A list holds tens of thousands of rows across several accounts, so it renders only the rows in view, and moving through it re-renders only the rows that change.

## Pattern

The list is a WAI-ARIA grid, after the Authoring Practices' data grid: read only, one row per conversation. A listbox doesn't fit, because its options can't hold controls, and each row holds a checkbox and quick actions. A grid also tells a screen reader to pass single letters such as J, K and X through to the app, which a list of buttons does not, and it carries each row's checked state as `aria-selected`.

```text
section  (the scroller and a ui-sdk scroll area's viewport, named after the place: "Inbox", "Search results", "Scheduled emails")
└── grid  aria-rowcount, aria-multiselectable in the mailbox
    └── row  aria-rowindex, aria-selected when checked
        ├── gridcell  the conversation
        │   ├── button  Copy code, when a one-time code is available
        │   ├── button  the open control, named by the row's label, aria-current while it has mailbox focus
        │   └── checkbox  "Select <subject>", in the mailbox only
        └── gridcell  the quick actions, Kisa Buttons and the Star toggle, named for their row
```

The unread dot sits directly before the sender. It fades when the conversation is read or marked unread, and the sender glides into or out of its room. Hovering or focusing a row slides the checkbox in from the left, moving the dot and sender together by 24 pixels. The subject, preview and attachments keep their left edge. With reduced motion the same change is immediate. A checked row keeps its tick and a stronger fill when the pointer leaves. While any rows are checked, the bulk selection bar takes over the actions. A separate leading line marks the current conversation, including when it is also checked.

When a conversation has a [one-time code](mail-engine.md#one-time-codes), **Copy code** fills an 88-pixel-wide column at the left edge of the row. The sender, subject and preview stay together in the middle as the checkbox appears and the quick actions slide in from the right. Clicking it copies the latest code and marks the conversation read without opening or checking it. On success, the icon and label fade and slide into a checkmark and **Copied** for one second. Copying again restarts the timer. Reduced motion keeps only the fade, and disabling animations makes the swap instant. Only errors show a toast. A failed copy leaves read state alone.

The row slides aside by 48 pixels per column to reveal its quick actions. Each button fills its cell edge to edge, with the icon centered and the keyboard focus outline inside the cell. The first column holds Mark as read or unread with Star (Not spam in Spam). The second holds Archive for conversations in the Inbox and Trash or Delete forever. Two actions share a single column. An action alone in its column fills the height.

The scroller renders as the viewport of a `ScrollArea` from `@/components/ui/scroll-area`, so its scrollbar floats over the rows' trailing edge, macOS-style, and shows while the list scrolls, rather than taking a lane that would stop the edge-to-edge rows short. The bridge also lists that scroll area under the list's name, with no actions; naming the list still reaches the list.

In a list ordered newest first, the mailbox and searches without words, the first conversation of each day carries that day's heading ("Today", "Yesterday", a weekday for the week behind us, then a date), from `mail/thread-day-headings.ts`. The heading sits inside the row, above its cell, so rows stay the grid's only items and keys, focus and painting are untouched; it is `aria-hidden`, since a row holds only cells and its label already says the date. Only rendered rows compare their day with the row before them, so a long list costs nothing more. Results ranked by relevance get no headings.

The day in view is pinned at the top of the list. Rows are positioned absolutely, so a heading inside one can't stick past its own row; instead `PinnedDayHeading` (`components/mail/day-heading.tsx`) sits sticky in the scroller before the grid, taking no room, and on every scroll reads the rendered rows' `data-day`, `top` and height through `getPinnedDayHeading`. It shows the day of the first row still in view and moves up as the next day's heading arrives, so the two meet edge to edge; it moves itself, and React renders only when the day changes. It finds the scroller from where it sits, since the list's ref attaches after its first layout effect. A band draws its own top line a pixel above its row, over the previous row's divider; the pinned band hides that line above the list, which therefore has no top fade.

Rows are positioned absolutely, so `aria-rowcount` and `aria-rowindex` say where a rendered row sits in the whole list. Scheduled reports `-1` while more pages may load. A trailing note, such as "Fetching the next chapter…" or a failed page with Try again, sits after the grid rather than in it.

## Focus

Mailbox focus, the conversation `J` and `K` move to, is DOM focus on that row's open control. It is the store's `selectedThreadId` (Scheduled keeps its own), which the list is controlled from and reports to through `onCurrentChange`; the open control carries `aria-current`. Focusing a row's open control, by a click or a screen reader, makes it current.

- The grid is one tab stop at the current row's open control or the first row rendered. `Tab` and `Shift+Tab` move between controls and can leave the grid in both directions.
- `J` and `K` are `@/hotkeys` commands that call the list's controller. The vertical arrows are commands while focus is outside the list; inside it, `@/hotkeys` leaves them to the grid, as it does for any grid, so a press moves once. Both paths run the same move.
- A fresh move starts from the first row in view going down, or the last going up. Ordinary moves center the row smoothly; moves less than 150 ms apart scroll at once. The list scrolls itself and focuses with `preventScroll`, so focus never jumps the scroll.
- `ArrowRight` and `ArrowLeft` follow the visual order of Copy code (when present), the open control and the quick actions. The order reverses in right-to-left layouts. With conversations checked, only the quick actions are hidden. Pressing `Enter` or `Space` on Copy code copies the code.
- `Enter` or `Space` activates the open control. `L` or `O` opens the focused conversation and `Mod+Enter` opens it in a separate window. They leave the list in place while any conversations are checked. A click on a row while conversations are checked adds or removes it instead.
- `H` or `Escape` clears the checked rows and mailbox focus, and moves focus from a row to the list itself.
- When the current row leaves, as after `Mod+D`, mailbox focus moves to the row that takes its place, or to the row before it at the end (`item-removed`). Focus inside the row that left follows it there through `createFocusRecovery`.
- While a conversation is open over the mailbox, the list is `inert`, so the reader receives the arrow keys. When the reader closes, the list restores focus to the current row if focus hasn't moved elsewhere. It keeps an already visible row in place.

## Checked rows

The checked set is the store's `checkedThreadIds`; the list reports a whole new set through `onCheckedChange`, with `drag`, `shortcut`, `escape-key` or `item-removed` as the reason. `X` and an agent toggle a row through `createSelection`. Rows that leave the list leave the set. `Mod+A` selects all loaded rows through the same controller. It stops at the 5,000-conversation bulk limit and leaves the selection unchanged when the list is larger. Pressing it again keeps the selection. Later arrivals and subsequent pages stay unchecked. Kisa checks manual selections against the same limit before showing optimistic changes. The IPC schema accepts 1 through 5,000 targets. Main groups requests by account and deduplicates thread IDs within that account in one pass. Each account is processed in rounds of up to 200 so the interface can restore just the conversations that failed. `F5` reloads the current local list, reruns the active search or retries a failed page through the same action as Try again. Synchronization with the server runs independently.

While the reader covers the list, `Shift+J` and `Shift+K` open the next and previous conversation in the current mailbox or search order. The list reveals the target without taking focus away from the reader. A conversation may leave an unread-only list as soon as it opens. The list remembers its adjacent account and thread keys and accepts only targets still in the current result set.

Pressing and dragging across rows paints their checked state. A press on a row is followed by `bindDrag` with a 15-pixel `threshold`: it captures nothing until the pointer has moved 15 pixels along either axis from where it went down, so a press that lifts sooner stays a click, and painting starts in `onStart`; a press on a checkbox paints at once. The drag then follows the pointer, finds the row under it by hit testing, and scrolls with `createAutoScroll` (64 pixels from an edge, up to 18 pixels a frame), also while the pointer overshoots the list by up to 32 pixels. The rows between the press and the pointer take the painted state, the opposite of the pressed row's; every other row keeps what it had when the drag began, so moving back restores the rows crossed on the way. The click that ends a drag doesn't open the row. The paint commits once, as `onCheckedCommit`, and screen readers hear how many conversations are selected, as they do when Escape clears them.

## Virtualizing

`createVirtualizer` renders the rows in view and eight past each edge, estimated at 88 pixels (105 in Scheduled) and measured as they render. The initial measurement runs before paint. Later resize notifications are combined per row until the next animation frame. A measurement can resize the scroll area itself, so it runs outside the observer callback. Each measurement looks up the row's current index by key, and a row that leaves cancels its pending measurement. The current row stays rendered while scrolled away, so focus is never dropped.

- A row above the viewport that measures taller or shorter than estimated moves the scroll position with it, so the rows in view stay put; the virtualizer does this itself.
- When rows come or go above the first row in view, as new mail arrives at the top, the list keeps that row where it was by moving the scroll position after React has placed the rows. At the very top of the list it does not: new mail shows at the top, and the rows below move down.
- Reaching the last rows asks for the next page through the list's `onRowsRendered`, under the same rules as before: not while one is loading, and not after a failure until Try again.

Rows are memoized and keyed by `${accountId}:${threadId}` (Scheduled by account and draft), and each part hears only the state it reads through `selects`, so moving focus re-renders the two rows that gain or lose it.

## Motion

Rows fade in and out and the rows below slide into place with Motion: `AnimatePresence` and a `layout="position"` row rendered through the row part's `render` prop, in the mailbox, search results and Scheduled alike. ui-sdk leaves sliding items to CSS, View Transitions or a motion library, and a CSS transform transition would also animate the scroll anchoring above, which Motion's measured layout doesn't. A row is placed with `top`, since Motion's layout animation owns its `transform`. A Scheduled row leaves only once main has canceled or discarded it, so while it fades out it is `inert`, and a second press can't ask again. The quick actions and selection bar also use Motion; `.reduce-animations` and the system setting turn them off through `MotionConfig`.

## Agents

The list is one component in the agent bridge, named after its place. Its actions are `open` and, in the mailbox, `toggle`; both take a row's key or its subject, and the bridge refuses a subject two rows share. An agent's `open` always opens. Each row's controls carry the row's name ("Select Lunch", "Mark Lunch as unread", "Star Lunch", "Archive Lunch", "Trash Lunch"), with the account added when the view mixes accounts. Trash, in a row and in the selection bar, and Report spam, in the selection bar and a conversation's titlebar, carry `data-agent-confirm`; Delete forever asks through `useConfirm`, whose confirming button carries it instead.

## Tests

The list has no automated tests: Kisa's suite covers the mail engine, the store, credentials and message privacy, not the renderer. Check keys, presses, drags, focus recovery, the selection bar, paging, scroll anchoring and a long list by hand in the running app.
