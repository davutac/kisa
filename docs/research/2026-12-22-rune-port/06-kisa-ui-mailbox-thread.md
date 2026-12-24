# 06. Mailbox list, search bar and conversation: visual and behaviour spec

Read from source on 2026-12-22. Nothing here was measured in a running app: pixel values are Tailwind classes resolved by hand, colours are converted from oklch by script. Where a value could not be confirmed it says so.

Path short forms:

- `R/` = `apps/desktop/src/renderer/src/`
- `CM/` = `R/components/mail/`
- `UI/` = `R/components/ui/`
- `main/` = `apps/desktop/src/main/`, `shared/` = `apps/desktop/src/shared/`
- `rune/` = the Rune checkout at rev `d6b9a6262ee1b30900a6e5128bb5462831204e89`

"13/20 500" means font size 13px, line height 20px, weight 500. "Muted" means the muted-foreground colour. Icons are Lucide, named as in `lucide-react` without the `Icon` suffix.

---

## 1. Tokens used on these screens

### 1.1 Colours (`R/assets/main.css:57-142`)

| Token                             | Light   | Dark      |
| --------------------------------- | ------- | --------- |
| background                        | #f7f7f9 | #101011   |
| foreground                        | #0a0a0a | #e7e7e9   |
| card, popover                     | #ffffff | #171717   |
| card / popover foreground         | #0a0a0a | #fafafa   |
| primary                           | #171717 | #e5e5e5   |
| primary-foreground                | #fafafa | #171717   |
| secondary                         | #e6e7e9 | #1c1c1c   |
| muted, accent                     | #e6e7e9 | #262626   |
| secondary / accent foreground     | #171717 | #fafafa   |
| muted-foreground, ring            | #606060 | #a0a0a5   |
| unread                            | #3168b7 | #90b8ee   |
| mail-star                         | #b26a00 | #fac05c   |
| destructive                       | #e7000b | #ff6467   |
| border                            | #e5e5e5 | white 5%  |
| input                             | #c2c4c8 | white 15% |
| "Copied" text (emerald 700 / 400) | #007a55 | #00d492   |

`foreground/7` in a class means that colour at 7% alpha. The dark card #171717 is the same colour as `DARK_CANVAS` rgb(23,23,23) in the email repair (`R/mail/email-dark-surface.ts:30`); keep them one constant.

### 1.2 Radius, type, motion

- `--radius` 13.2px. sm 7.92, md 10.56, lg 13.2, xl 18.48, full = pill (`R/assets/main.css:10-55`).
- `text-xs/relaxed` 12/19.5, `text-xs` 12/16, `text-xs/5` 12/20, `text-[13px]/5` 13/20, `text-sm` 14/20, `text-base` 16/24, `text-lg` 18/28. Family Geist Variable.
- Three easing curves are in use and they differ:
  - Motion `easeInOut` and CSS `ease-[ease-in-out]`: cubic-bezier(.42, 0, .58, 1) (`R/lib/motion.ts:8-16`).
  - Tailwind `transition-*` default and the `ease-in-out` class: cubic-bezier(.4, 0, .2, 1), 150ms unless a duration is given (`node_modules/tailwindcss/theme.css:436,492-493`).
  - Motion `easeOut` (selection bar only): cubic-bezier(0, 0, .58, 1).
- Reduced motion or the app's animations setting off: Motion durations become 0 (`R/lib/motion.ts:11`) and `.reduce-animations` stops every CSS animation and transition (`R/assets/main.css:187-192`).
- Shadows: lg = `0 10px 15px -3px black/10, 0 4px 6px -4px black/10`; md = `0 4px 6px -1px black/10, 0 2px 4px -2px black/10`; 2xl = `0 25px 50px -12px` with its colour (`theme.css:409-412`).
- Text is not selectable by default (`main.css:153`); this spec says "selectable" where it is. The pointer stays an arrow over buttons (`main.css:177-180`) except where noted.

### 1.3 Shared controls

- **Button** (`UI/button.tsx:12-49`): radius md, 12/19.5 500, 1px transparent border, all properties 150ms, press scale .97 (never on popup triggers), disabled opacity .5, focus ring 2px `ring`. Sizes as height / x padding / icon: default 28/8/14; xs 20/8/10 with 10px text and radius sm; sm 24/8/12; lg 32/10/16; `icon` 28 square/14; `icon-sm` 24 square/12; `icon-xs` 20 square/10. Gap 4.
- **Variants**: secondary = secondary fill, hover 80%; ghost = no fill, hover `muted` (dark `muted/50`) with foreground text; outline = `input/20` (dark `input/30`), hover `input/50`; link = primary text, underline on hover at 4px offset.
- **Quiet destructive** (`R/lib/action-hierarchy.ts:24-25`): neutral at rest; hover fill `destructive/10` (dark `/20`), text destructive.
- **Tooltip** (`UI/tooltip.tsx`): opens with no delay, foreground fill with background text, radius md, padding 6/12, 12px, max width 320, offset 4, opacity plus scale from .95 over 100ms, 10px arrow. Closes at once when its trigger is pressed. Plain HTML `title` attributes (used on list rows) are the system's own tooltip instead; keep the two apart.
- **Popup list** (`UI/popup-styles.ts`, `UI/menu.tsx:33-165`): popover fill, 1px ring `foreground/10`, radius lg, padding 4, shadow md. Item min height 28, gap 8, radius md, padding 4/8, 12/19.5, highlighted fill `foreground/10`, icons 14. No open or close animation.
- **Kbd** (`UI/kbd.tsx:14`): 20 high, min 20 wide, radius lg, x padding 4, 10px 500, muted fill.
- **Badge** (`UI/badge.tsx:9`): 20 high, pill, x padding 8, gap 4. `count` variant (17): 16 high, min 16 wide, x padding 4, fill `foreground/10`, text `foreground/80`, 10px 500 tabular.
- **Scrollbar** (`UI/scroll-area.tsx:35,50`): floats over content, 10px lane with 2px padding, 6px pill thumb `foreground/25` (hover or drag `/40`); fades in 100ms, out 200ms; shows only while scrolling.
- **Empty block** (`UI/empty.tsx:19-94`): centred column, gap 16, padding 24; tile 32px radius md muted fill, 16px foreground icon, 8 below; title 14/20 500 tight tracking; description 12/19.5 muted; text max width 384, balanced wrapping.

---

## 2. Mailbox list row

Source: `CM/thread-item.tsx`, `CM/mail-row.tsx`, `CM/thread-quick-actions.tsx`.

### 2.1 Box

- Full width, absolutely placed at its virtual offset, bottom border 1px `border/60` (`thread-item.tsx:361,381`).
- Padding 12 vertical, 16 horizontal; three lines (sender 20, subject 20, snippet 20) with 2px gaps (`mail-row.tsx:77,88`). **Height 88 + 1 border = 89.** Attachments add 2 + 4 + 24 = 30. A day heading inside the row adds 31.
- Height estimate before measuring: 88 (`thread-list.tsx:787`). Real heights are measured, so the port must also measure.
- Base fill background. State fill replaces it, last match wins: hover `foreground/4`, selected `foreground/7`, checked `foreground/10` (`mail-row.tsx:46-50`), 100ms (`UI/item.tsx:41`).
- Selected also draws a bar at the left edge: 2px wide, full height, `foreground/65` (`mail-row.tsx:58`).
- One invisible button covers the whole content cell and opens the conversation (`mail-row.tsx:82-87`). Attachments and the checkbox sit above it.

### 2.2 Columns, left to right

1. **Copy code cell**, only when the thread has a one-time code: 88px wide (`mail-row.tsx:56`), section 2.6.
2. **Content cell**, flexible. Its right margin animates from 0 to the width of the actions, 260ms easeInOut, so text re-truncates while the actions appear (`mail-row.tsx:61-65`).
3. **Hover actions**, pinned to the right edge over the freed space, section 2.5.

### 2.3 Lines

**Sender line** (`thread-item.tsx:223-295`), gap 8, one line:

1. Unread dot 8px `unread`, only when unread (`CM/unread-dot.tsx`).
2. Sender name, or the address when there is no name: 13/20 500, unread 600, truncated; hover title is the raw From value.
3. Address, when a name exists: 12px 400 muted, 6px left margin, truncated.
4. Star 14px filled `mail-star`, if starred and the mailbox is not Starred (270-275).
5. Send icon 12px muted, if the thread has sent mail and the mailbox is not Sent (276-281).
6. Account chip, only when the list mixes accounts: pushed right, max 35%, 11px muted, 12px provider icon, gap 4, title is the address (`R/components/accounts/account-chip.tsx:14-21`).
7. Date 12px tabular, 4px left margin after a chip, otherwise pushed right. Unread: foreground 500. Read: muted. No tooltip (284-294).

**Subject line** (299-329), gap 8:

1. Subject 14/20 truncated. Unread 600 foreground; read 400 `foreground/85`. Empty subject shows `(No subject)`.
2. MessagesSquare 12px and the count, 12px tabular muted, gap 4, only when the thread has more than one message.
3. Label pills, section 2.4.

**Snippet** 13/20 muted, one line (421). **Attachments** (424), section 2.7.

Screen reader name of the row: `SUBJECT, from FROM, in ACCOUNT, DATE, unread, starred, N messages, sent`, leaving out what does not apply (60-76). Control names use the subject or `No subject`, plus ` in ACCOUNT` when accounts mix (79-86).

### 2.4 Label pills in a row

`CM/label-badges.tsx`, `CM/mail-label-badge.tsx`:

- 20 high, pill, x padding 8, 12px 500, muted fill and text, or the label's own `background` and `text` colours (`R/mail/label.ts:28-33`). Max width 224.
- At most 2, then a `+N` count badge. The group takes at most 42% of the line, gap 4 (`label-badges.tsx:15,92`).
- Left out: UNREAD, STARRED, SENT, and the label of the mailbox being shown (`label-badges.tsx:52-59`). System labels show only when the account's `showSystemLabels` is on.
- Order: system labels first, then by display name, numeric and case-insensitive (`R/mail/label.ts:20-23,43-49`). Display names: Drafts, Important, Inbox, Sent, Spam, Starred, Trash, Unread (9-18).

### 2.5 Hover actions

- Revealed while the row is hovered or selected, **and nothing is checked** (`thread-item.tsx:351-352`).
- Card fill, pinned top, bottom and right, two-row grid, 48px columns, buttons filling their cells with no dividers or gaps (`mail-row.tsx:14-17,98-130`). Opacity 0 to 1, 180ms easeInOut after a 50ms delay. Inert while hidden.
- Column 1: read toggle, then Star (or Not spam in Spam). Column 2: Archive, then Trash (or Delete forever). A single action in a column fills it; with two actions in all there is one column (`thread-quick-actions.tsx:34-45,66-82`).
- Icons 16px muted, hover fill muted and text foreground, no press scale, inset focus ring.

| Action | Icon | Title | Accessible name |
| --- | --- | --- | --- |
| Read | MailOpen when unread, Mail when read | `Mark as read` / `Mark as unread` | `Mark NAME as read` / `as unread` |
| Star | Star; filled `mail-star` when on | `Star` / `Remove star` | `Star NAME` |
| Not spam | Inbox | `Not spam` | `Mark NAME as not spam` |
| Archive | Archive | `Archive` | `Archive NAME` |
| Trash | Trash2, quiet destructive | `Move to trash` | `Trash NAME` |
| Delete forever | Trash2, quiet destructive | `Delete forever` | `Permanently delete NAME` |

Titles add the shortcut only while the row is the selected one and nothing is checked (`thread-item.tsx:430`, `thread-quick-actions.tsx:52-64`).

### 2.6 Copy code cell (`thread-item.tsx:88-159`)

- Min height 88, right border 1px `border/60`, 11px muted, no hover fill, no press scale.
- 16px Copy icon above `Copy code`, gap 6. After copying: Check and `Copied` in emerald.
- The two faces share one grid cell and cross over 150ms cubic-bezier(.4,0,.2,1): the first leaves to y -4, scale .95, opacity 0; the second arrives from y +4, scale .95. Reduced motion keeps only the fade.
- Returns after 1000ms. Copying again restarts the wait without replaying the change.
- Title `Copy latest one-time code and mark as read` when unread, else `Copy latest one-time code`. Success announces `Copied`.
- Failure toast: `Could not copy one-time code`. On success an unread thread is marked read with no toast (`R/mail/use-thread-actions.ts:345-361`).

### 2.7 Attachment pills

`CM/attachment-pill.tsx:22-46`, `CM/attachment-list.tsx:101-153`:

- 4px above, gap 6, at most 3, then `+N`.
- 24 high, max 256 wide, radius sm, 1px border, card fill, `foreground/80`, x padding 8, gap 6, 12px 500. Icon 12px: Eye when a preview exists, else Download; spinner while it runs. Type label after a 1px divider: 10px 600, tracking .025em, muted, 6px left padding. Hover fill muted.
- Title and name `Preview NAME (TYPE)` or `Download NAME (TYPE)`. All pills in the list are disabled while one runs.
- Which types preview, and the type labels: `shared/attachments.ts:74-123`.
- Failure toasts when the call throws: `Could not save attachment`, `Could not open attachment preview`; otherwise the engine's own error text.

### 2.8 Checkbox slide

- Checkbox revealed while the row is hovered, selected or checked (`thread-item.tsx:414`).
- The sender group slides from x -24 to 0 and the checkbox fades 0 to 1, both 260ms cubic-bezier(.42,0,.58,1) (202-203, 225-239). Only the sender line moves; subject and snippet stay.
- Checkbox 16px, radius 4, fill `input/50` (dark `input/80`), 1px `muted-foreground/80` border when unchecked. Checked: primary fill, 14px Check in primary-foreground, no transition on the check (`UI/checkbox.tsx:20-25`). The hit area is larger than the box: 8px each side horizontally in a row (243).

### 2.9 Dates (`R/mail/mail-date.ts`)

Buckets are calendar days in the current zone, not elapsed hours.

| Offset | Compact (rows) | Heading |
| --- | --- | --- |
| Today | time, `h:mm` in the locale's 12/24h form | `Today` |
| 1 day either way | `Yesterday` / `Tomorrow` | same |
| 2 to 6 days ago | short weekday | long weekday |
| Same year | `MMM d` | long month and day |
| Other year | `MMM d, y` | with year |

`detailed` appends `, TIME` to every day but today (157-172). Exact form for tooltips: full date plus short time (174-177). All words and order come from the system locale through `Intl`, so the port needs ICU or `NSDateFormatter` / `NSRelativeDateTimeFormatter`, not hand-written English. The calendar is re-read every 60s and on window focus (`R/hooks/use-calendar.ts:11,39-85`).

### 2.10 Entering, leaving, moving

- Row opacity 0 to 1 on entry, to 0 on exit, 160ms easeInOut; inert while leaving (`thread-item.tsx:362-379`).
- Rows whose place changed slide to it, 240ms easeInOut, position only, never stretched (`layout="position"`).
- Identity is `accountId:threadId`. Two accounts may hold the same thread id.

---

## 3. Day headings

- Shown only when the whole list is newest first (`R/mail/thread-day-headings.ts:11-15`), so relevance-ordered search results usually have none.
- Band 32 high, x padding 16, background fill, 1px top and bottom border `border/60`, 12/16 500 muted. It overlaps the row above by 1px, so it adds 31 to its row (`CM/day-heading.tsx:14-26`). Hidden from screen readers.
- One pinned copy sits at the top of the list (offset -1px, above rows). It shows the day of the first row whose bottom is below the scroll top. As the next day arrives it is pushed up: `y = min(0, nextDayTop - scrollTop - 31)` (`thread-day-headings.ts:53-79`).
- When grouped by day the list's top edge fade is off; the bottom fade stays (`thread-list.tsx:104-108`).
- Edge fade otherwise: size min(12%, 40px), growing in over the first or last 96px of scroll (`R/assets/utilities.css:156-243`).

---

## 4. List behaviour

Source: `CM/thread-list.tsx`, `R/primitives/mail-list.ts`, `R/mail/thread-selection.ts`, `CM/use-conversation-navigation.ts`.

### 4.1 Two selections

- **Current** row: one, moved by keys, shown by the bar and 7% fill, target of single-row shortcuts.
- **Checked** rows: any number, shown by the checkbox and 10% fill, target of bulk actions. While any row is checked, shortcuts act on the checked set (`thread-list.tsx:316-466`).

### 4.2 Moving

- Next and previous stop at the ends (`mail-list.ts:320-323`).
- With no current row, start from what is on screen: the first row whose midpoint is visible going down, the last going up (`thread-selection.ts:59-83`).
- The new row is scrolled to the centre. Smooth, unless the last move was under 150ms ago, then instant (`thread-selection.ts:13,24-31`).
- Left and Right step between copy code, the row, and its actions, and stop at the ends; swapped in right-to-left layouts (`mail-list.ts:353-385`). Arrows with Alt, Ctrl or Cmd are ignored.
- The current row stays mounted when scrolled away (`mail-list.ts:185-189`).
- If the current row leaves the list, the next row still listed becomes current, else the previous one; focus follows; checked rows that left are dropped (`thread-selection.ts:90-112`, `mail-list.ts:518-560`).

### 4.3 Checking and drag painting

- Clicking the checkbox, `X`, or dragging. A press on a row starts painting after 15px of movement (`thread-selection.ts:12`); a press on the checkbox paints at once.
- Every row between the start and the pointer takes the start row's new state; rows the drag backs away from return to what they were (`mail-list.ts:119-153`).
- Within 64px of an edge the list scrolls at up to 18px per frame, and keeps going up to 32px outside it (`mail-list.ts:91-95`).
- The click that ends a drag does not open a row (595-611).
- Announced after a drag or clear: `N conversations selected`, `1 conversation selected`, `Selection cleared` (`thread-list.tsx:308-312`).
- Limit 5,000: `Select up to 5,000 conversations. Narrow the selection first.` (`thread-selection.ts:15-18`). Applied to Select all and again to any bulk action.

### 4.4 Virtualization, anchoring, paging

- 8 rows kept beyond each edge (`mail-list.ts:90`).
- When rows change above the viewport, the first visible row keeps its screen position, except when already at the very top, where new mail pushes down (`mail-list.ts:503-516,614-643`).
- Next page is asked for when the last row becomes visible, there is more, nothing is loading and the last attempt did not fail (`R/mail/mailbox-threads-load.ts:68-85`).
- Changing mailbox, account, search or reload scrolls to the top (`thread-list.tsx:715-722`).
- Opening a conversation covers the list; it stays mounted and inert, so scroll position survives (`R/routes/index.tsx:353-377`).

### 4.5 Opening

- Click, Enter, `L` or `O`. With the setting for new windows on, a pop-out opens instead and the row is only selected.
- From the reader, Shift+J and Shift+K open the next and previous conversation. The neighbours are remembered when it opens, because opening an unread one can remove it from an unread-only list, and are used only if still listed (`use-conversation-navigation.ts:47-97`).
- On closing, focus returns to the row unless it went elsewhere (55-70).
- Failure: `Could not open the conversation in a new window` (`R/routes/index.tsx:328`).

### 4.6 Data rules that show on screen

From `R/mail/use-mailbox-threads.ts` and `R/mail/mailbox-model.ts`:

- Order: latest date descending, then account id, then thread id, both ascending (`mailbox-model.ts:26-41`).
- A place seen before shows its last rows instantly; the fresh first page then merges in.
- A page read is thrown away and repeated if a list change arrived while it ran (176-210).
- Retry repeats whatever failed: the next page, or the first (335-343). Fallback error `Could not load mail` (65).

---

## 5. Empty, loading, error and trailing states

Placeholder: the empty block, inset 16 inside the list, announced politely (`thread-list.tsx:267-282`).

- **Loading:** spinner, `Checking the post…`.
- **Failed:** CircleAlert, `Could not load this mailbox`, the error text, then a secondary xs button `Try again`.
- **Empty:** icon per place: Inbox, Send, Star, ShieldAlert, Trash2, Tag; Search for results (151-186).

| Place | Title / message | With Unread on |
| --- | --- | --- |
| Inbox | `A rare sight: inbox zero` / `No mail here yet. Kisa is checking the post in the background.` | `Inbox zero, achieved` / `Nothing unread. The tiny red badge has been defeated.` |
| Starred | `No starred conversations` / `Star a conversation to keep it here.` | `Nothing unread here` / `Every starred conversation has been read.` |
| Sent | `No sent conversations yet` / `Messages you send will appear here.` | same |
| Spam | `Suspiciously quiet` / `The internet is behaving. For now.` | `Nothing new to investigate` / `You've caught up with the suspicious characters.` |
| Trash | `Trash is empty` / `Conversations you delete will appear here.` | same |
| Label | `No conversations with this label` / `Conversations labeled NAME will appear here.` | `Nothing unread here` / `Everything labeled NAME has been read.` |

(`R/routes/index.tsx:36-96`)

**Search results** (174-198): loading `Searching your mail…`; failed `Could not search your mail`; none `No indexed mail matches` / `Try another word or remove a filter.`; too short `Keep typing` / `Search starts after two characters.`

**Trailing note** after the last row, 16 vertical padding, 14px muted, centred (`thread-list.tsx:286-306`): `Fetching the next chapter…` while there is more; otherwise `Indexing your mail…`, or `Indexing your mail — back to MONTH YEAR` (not in Spam), or `Showing the top 200 matches`. A failed page shows the error in 14px destructive beside `Try again`.

---

## 6. Selection bar

`CM/thread-selection-bar.tsx`. Shown while anything is checked. The list keeps 80px free below its last row while it is up, 16 otherwise (`thread-list.tsx:571`).

- Centred, 16 above the list's bottom edge, max width 100% minus 32, height 44, pill, padding 6, gap 6. Popover fill at 90% over a 24px backdrop blur, 1px ring `foreground/10`, shadow lg (236).
- Enters and leaves with opacity and 12px of y, 200ms easeOut (230-248).
- Buttons 32px round, 14px icons, ghost. Tooltips above with shortcut. Separators 1 by 20, 2px side margin.

Order (251-461):

1. `N selected`, 12px muted tabular, x padding 10; X `Clear selection`. Separator.
2. Archive `Archive`; Inbox `Not spam`; MailOpen `Mark as read`; Mail `Mark as unread`; Star `Star` / `Remove star`; Tag `Labels`. Separator.
3. ShieldAlert `Report spam`; Trash2 `Move to trash` / `Delete forever`.

- Read and unread are always shown and disabled when they would change nothing. The others are absent when they do not apply (`thread-list.tsx:342-463`): Archive acts only on checked rows in the Inbox; Not spam only if all are in Spam; Report spam only if the bulk action is Trash.
- Star stars unless every starrable row is already starred (`getBulkStarTarget`).

**Label menu** (371-446): 240 wide, above, centred. One group per account headed `ACCOUNT · N`. Items: Tag icon filled with the label's colour, name, `Some` in 10px muted when only part has it, a check when all do. Choosing adds it unless all have it, and changes only the rows that differ. Empty: `Loading labels…`, `No labels`, `No labels for this account`.

**Delete forever** asks first (`CM/delete-forever-confirmation.tsx`). One: `Delete conversation?`, the subject in 500 foreground, then `This conversation will be permanently deleted from the mail server. This action cannot be undone.` Several: `Delete N conversations?` / `N conversations will be permanently deleted from the mail server. This action cannot be undone.` Buttons `Cancel` (focused first) and `Delete forever`.

---

## 7. Titlebar breadcrumb

`CM/mailbox-breadcrumb.tsx:86-190`. 14px muted, gap 8, separators `/` at `muted-foreground/70`.

- Scope crumb: House 16px, or the provider icon, then `All accounts` or the address; opens the Inbox. With a conversation open its text hides when the titlebar is 672px or narrower.
- Parent labels: links, max 192 wide, hover foreground.
- Current mailbox: 500. With a conversation open it becomes the back button, and the subject follows as a heading, 14px 600, truncated, `(No subject)` when empty.
- Back button titles: `Back to inbox`, `spam`, `sent`, `starred`, `trash`, or the label's name (`R/routes/index.tsx:98-116`).
- 16px left inset beside the sidebar, so crumbs line up with row text.

---

## 8. Search command bar

`CM/mail-search/mail-search-command-bar.tsx`, `R/mail/search-query.ts`, `R/mail/use-mail-search.ts`.

### 8.1 Frame

- Overlay black 80% plus 4px blur, fade 100ms. Panel top at 14% of the window, 640 wide (window minus 32 when smaller), radius xl, popover fill, 1px ring `foreground/10`, shadow 2xl in black 40%, opacity plus scale from .95 over 100ms (`UI/dialog.tsx:30,53`, bar 406-410).
- App shortcuts are silenced while open (402).

### 8.2 Field row (315-350)

- 56 high, x padding 16, gap 12: Search icon 16 muted, pills, input 16/24 min 96 wide.
- Placeholder `Search all mail` from the Inbox, else `Search PLACE` (`mail-search-bar.ts:22-26`).
- Pills take at most half the row and scroll sideways with edge fades, gap 4. A pill: 24 high, muted fill, padding 8 left and 2 right, field name muted 400, value 500 max 192, 20px round X with 12px icon, hover `foreground/10` (`mail-search-filter-pill.tsx`). Name: `Remove from:x filter`.
- Backspace in an empty input removes the last pill. Escape closes at once.

### 8.3 Parsing (`search-query.ts`)

- Fields `from`, `to`, `subject`, `has`, `is`; `is:` accepts only `starred` when typed (33-57). `label:` and `is:unread` typed by hand stay plain text.
- Split on whitespace; double quotes group and are removed; an open quote runs to the end (70-99).
- A `field:value` becomes a pill only once something follows it (211-237). The last unfinished one is the draft that completions serve (249-269) and it already counts in the live search (298-308).
- Equal filters are not added twice, ignoring case (131-141).
- The current place and Unread filter are added silently (161-187): Inbox adds nothing and searches all mail but Spam.
- Free text needs 2 characters; filters alone run at once (18-25).

### 8.4 List

Max height min(448, 55% of the window), x padding 4, bottom 6, vertical edge fades, no visible scrollbar. Group heading 12px 400 muted, padding 12/12/6. Item min 36 high, radius lg, padding 8/12, gap 12, 14px, icon 16 muted and foreground when highlighted, highlighted fill `foreground/10`. Arrow keys do not wrap (`UI/command.tsx:19-32`).

Section order (`mail-search-bar.ts:57-75`): while a filter is being typed, completions first, then conversations; otherwise conversations first. `Results in the mailbox` with X `Clear search results` comes last, only while the list shows results. The highlight stays on its item while it is listed, else goes to the first (78-84). So Enter means "add the filter" while drafting and "show all results" otherwise.

**Conversations:** `Show all results` with the query text at the right, then up to 8 rows: Mail icon; dot and sender (600 when unread); subject 12/20 muted; account chip if accounts mix; date. None: `Searching…` or `Nothing matches in SCOPE.`

**Completions** (`mail-search-completions.ts`):

- No draft: heading `Filters`; `from:` person@example.com, `to:` person@example.com, `subject:` invoice, `has:` attachment, `is:` starred; narrowed by what is typed, or all if nothing matches.
- `from:` heading `From user`, `to:` heading `Sent to`: up to 50 people with name, address and message count, then `Use “X” as typed`.
- `has:` / `is:`: `has:attachment` / `is:starred`.
- `subject:`: `subject: X`.
- No items: heading and hint above the list. `No indexed sender answers to that name.`, `No sent-mail recipient answers to that name.`, `No search options match that value.`, `Type a value for this filter.`
- Icons: from UserRound, to Send, subject Type, has Paperclip, is MailOpen, label Tag (`mail-search-completion-group.tsx:21-28`).

**There is no highlighting of matched words** in results, rows or messages. "Highlighted" only means the keyboard item. Do not add it.

### 8.5 Footer (357-383)

Top border, padding 10/16, 12px muted, gap 16: up and down keys `Navigate`, `Enter` `Select`, `Esc` `Close`; right `Searching SCOPE` with the scope in foreground: `All mail` or the place, plus ` · unread only`. Keys here use radius md, x padding 6, 11px (77).

### 8.6 Running

100ms debounce; limit 200 in the list, 8 in the bar. Previous results stay until new ones land. A list change updates shown rows at once and searches again (`use-mail-search.ts:27-36,128-175`). Showing results closes the open conversation and clears both selections (`R/routes/index.tsx:336-351`).

---

## 9. Conversation view

### 9.1 Layout (`CM/thread-view.tsx:239-277`)

- Column with 1px gaps, 16 side and bottom padding, on the background colour; the gaps read as hairlines between cards.
- **Main window:** subject and actions live in the titlebar. The labels row sticks to the top in a background-coloured wrapper with 4 top padding and a 1px strip below, so messages never show through.
- **Pop-out:** a sticky header card (radius xl on top, padding 16, gap 8): subject 18/28 600 selectable, date 14px (hidden at 576px or narrower), actions. Labels follow and scroll away.
- `rounded-t-xl` is passed to the labels row in the main window case (232).
- The reader covers the list exactly and keeps a stable scrollbar gutter (`R/routes/index.tsx:363`).

**Loading:** spinner tile and `Untangling the conversation…`, fading in over 150ms after a 200ms wait, so cached conversations never flash it (38-52). **Failed:** MailOpen tile, the message, and an outline button with the back label (54-84).

### 9.2 Actions (`CM/thread-header.tsx:141-247`)

Date (12px muted, hidden at 672px or narrower), then 28px ghost buttons, gap 4, tooltips below: Inbox `Not spam`; Archive `Archive`; ArchiveRestore `Move to Inbox`; Star `Star` / `Remove star`; MailOpen or Mail `Mark as read` / `Mark as unread`; ShieldAlert `Report spam`; Trash2 trash label or `Delete forever`; a 1 by 16 divider; SquareArrowOutUpRight for the pop-out. Each is absent when it does not apply (`thread-view.tsx:204-220`), and its shortcut is off with it. `E` archives, or moves an archived conversation back.

### 9.3 Labels row (`CM/thread-labels.tsx`)

- Card, padding 12/16, gap 4, scrolls sideways without a scrollbar. 48 high.
- All labels as pills, including system ones if the account shows them. Own labels gain a remove X on hover: 12px box growing from width 0 with 2px margin and opacity, 150ms; right padding drops to 4; spinner while removing (`mail-label-badge.tsx:75-94`).
- None: a dashed pill `No labels`, border `muted-foreground/30`.
- Then a round 24px Plus (label menu, 224 wide) and the AI button. Menu copy: `Consulting the label maker…`, `No labels. This thread travels light.`, `Create new label`. A label with a change still on its way is disabled.
- Mod+L scrolls the row into view and opens the menu.
- AI button: round 24px Sparkles, or a spinner. Its fill is card inside a 1px rim showing a conic gradient (primary, secondary, accent, primary) turning once per 5s, with a soft 8px glow in primary at 8% (12px at 14% on hover) (`UI/button.tsx:8-9`). Tooltip `Categorize with AI · MODEL` / `Categorizing…`. Toasts `No new labels added`, `Added 1 label` / `Added N labels` (`CM/thread-categorize-button.tsx:57-62`), `Could not categorize this conversation`. Hidden when AI is unavailable.

### 9.4 Message (`CM/thread-message.tsx`, `CM/message-header.tsx`, `CM/message-participants.tsx`)

- Header, body and attachments are separate cards 1px apart. The last message rounds its bottom corners xl.
- **Header:** card fill, `foreground/7` when selected, hover `foreground/4`, 150ms. Padding 12/16, gap 12. The whole header is one button: `Expand message from X, DATE` / `Collapse…`. Height 64 with From and To, plus 20 for Cc and for Bcc.
- **Avatar:** 32px, radius lg, 4 from the top. The sender's BIMI image if there is one, else the first letter of the name or address in capitals (or `?`), 14px 500 `foreground/80` on `foreground/8` (`message-participants.tsx:56-74`). The image arrives as a data URL from main; the engine only looks it up for authenticated senders outside Spam (`shared/sender-trust.ts`).
- **Participants:** 13/20. Labels `From`, `To`, `Cc`, `Bcc`, 32 wide, 12px muted. Name 14px 600, at most 55%, then the address muted. Without a name the address is 500.
- **Copy an address:** hover fill muted, radius sm, copy cursor; a 12px Copy icon fades in over the end of the address on an 8px gradient, 150ms (`copy-email-button.tsx:28-46`). Title `Copy EMAIL`. Toasts `Email copied` with the address, `Could not copy email`.
- **Right side:** detailed date 12px muted, Chevron 12px turning 180 degrees when open, 150ms.
- **Expanding has no height animation.** The body appears and disappears at once; only the chevron and the fills move (`UI/accordion.tsx` adds none).
- **Selected message**, when there is more than one: a 2px `foreground/65` bar down its left edge, opacity 150ms (112-116). Pressing anywhere in an open message, including inside the email, selects it.

**Opening and moving** (`CM/use-thread-message-navigation.ts`, `CM/thread-conversation-store.tsx`): the latest message starts open and selected. J, K, arrows, N and P open and select the neighbour and jump to it at once, 80px below the top. `L` or `O` toggles, as does Enter on the focused header; Shift+O opens or closes all. New messages do not disturb what is open. Opening the conversation marks it read. No messages: `This conversation has no messages.`

### 9.5 Body (`CM/message-body.tsx`)

- Plain text: padding 16, right 48, 14px, line height 1.625, wrapping kept, selectable.
- HTML: a web view, min height 96, sized to its content, never scrolling itself.
- Copy, 24px ghost, 8 from the top and right: `Copy message body`. Toasts `Message copied`, `Could not copy message`.
- Colours, same size, 36 from the top: Sun `Show original colors` / Moon `Adapt colors to dark mode`. Only in dark mode, and only when the choice changes something (216-221).
- On a light page both icons are black with a 10% black hover.
- Copied text: the split message's text, else the plain part, else what the page shows (`innerText`), else the snippet (63-73).

### 9.6 Blocked images (`CM/remote-image-notice.tsx`)

Above the body, in its card: padding 4/16/8, 12px muted, gap 6. ImageOff 14, `Images are not displayed.` in 500 foreground, link `Show images below`, `·`, link `Always display images from EMAIL`. The last one appears only for an authenticated sender outside Spam. "Show" lasts until the message view goes away; "Always" is stored per account and also shows them now.

### 9.7 Quoted messages (`CM/message-quotes.tsx`)

- Only on an open message that is not the first and whose subject is not a forward (`CM/thread-conversation.tsx:225`).
- Padding 4/16/16, gap 8. TextQuote 14 muted, then one 24px outline chip per quote, nearest first, max 224: sender, and a 70% opacity date when the quoted message was found in the conversation. No sender: `Earlier message`. Scrolls sideways with fades.
- Pressing a chip opens its text below; pressing again closes it. None starts open. A matched one adds, at the right, ArrowUp `Show in conversation`.
- Panel: 1px border, radius md; the quote's own header line 12px muted on `muted/40`; then a message body like 9.5.

### 9.8 Attachments, replies, drafts

- Attachments: card, padding 16, gap 6, wrapping pills as in 2.7, all shown.
- Reply buttons under the conversation, 12 above, gap 8: `Reply`, `Reply all` (only when it differs), `Forward`. 32 high pills, secondary fill, 1px border, 16px icons, shortcut hint at 8 (`CM/message-actions.tsx`).
- **Saved draft** replaces them: a card, radius xl, bordered, padding 8, discard at the left and `Continue reply`, `Continue reply all` or `Continue forwarding` at the right. Without the original: `The original message for this draft is unavailable.` (`CM/thread-draft-actions.tsx`).
- One draft per conversation. The same action continues it; another says `A reply draft is already in progress` (and `reply all`, `forward`). While drafts load, wait; if that failed, load again (`CM/thread-draft-state.ts:25-47`).
- Toasts: `Could not load saved reply`, `Could not save draft`, `Could not discard draft`.
- Opening the composer scrolls it smoothly into view, then focuses it.

---

## 10. The email document

Source: `R/mail/email-frame.ts`, `email-surface.ts`, `remote-images.ts`, `email-dark-surface.ts`.

### 10.1 Which page a message gets (`message-body.tsx:176-221`)

- `hasOwnColors`: the HTML mentions `<font`, `bgcolor=`, `color:` or `background:` (`email-surface.ts:8-9`). `hasDarkRule`: it has a `prefers-color-scheme: dark` rule (11).
- No own colours: transparent page in the app's scheme.
- Own colours, light app: white page if there is no dark rule.
- Own colours, dark app: repaired in place, 10.4. If the repair gives up: white page, or the dark one if the message has a dark rule.
- "Show original colors": white page.

### 10.2 The document (`email-frame.ts:82-138`)

Port this template word for word. Main points:

- Policy (21-29): `default-src 'none'; font-src data:; form-action 'none'; img-src data: cid:` plus ` https:` when images are allowed, `; style-src 'unsafe-inline'; upgrade-insecure-requests`. Referrer `no-referrer`. `<base target="_blank">`.
- 14px/1.55 `system-ui`. Padding `0 48px 0 16px` on the card, `12px 48px 12px 16px` on a white page. The 48 leaves room for the copy buttons. On the card, 12px collapsing margins at both ends (69-72).
- `overflow-wrap: anywhere`, images max 100% wide, `cid:` images invisible but keeping their space, links in `LinkText` underlined at 2px.
- Every `<iframe`, `<link` and `<meta` start tag in the message is renamed `<param` first (34, 61-62). Renamed, not removed: removing can join the text around it into a new tag.

### 10.3 Remote images (`remote-images.ts:17-116`)

Until allowed, remote `src`, `srcset`, `poster` and `background` attributes are stripped and remote CSS `url()` becomes `url(about:blank)`. Remote means `http:`, `https:` or `//`. The policy above is the real barrier; stripping only avoids broken-image icons. The patterns are written to stay linear on hostile input.

### 10.4 Dark repair (`email-dark-surface.ts`)

Reads everything first, then writes only if it decides to. In document order, for each element, using **computed** style and layout:

1. More than 4,000 elements: give up (36, 415).
2. Background image of 2,500 square px or more: give up. Smaller: judge nothing on it (303-307).
3. Transparent background: same as its parent.
4. Page-like background (luminance at least .7, channel spread at most 32) not sitting on a kept colour: dropped to transparent. If narrower than 200px and a different shade than its page (more than 6 per channel), it becomes a chip instead: white 12% over what is behind (327-354).
5. Any other background is kept. One at least 200 wide counts as a band; a page-like one on another page-like shade counts as a card.
6. Text (elements with their own text, and every LI) below 4.5:1 contrast: turn the HSL lightness over if that helps, then step .04 toward readable (177-206). Text that did not need it gets its own colour written back if an ancestor was changed (378-403).
7. If bands, or cards, cover 40% or more of the body's height: give up (453-461).

Writes are inline `!important`. The result is stored in `data-kisa-surface` on the root, so running twice gives the same answer (472-499).

### 10.5 Where each piece should run

Page scripts stay off: `WKWebpagePreferences.allowsContentJavaScript = false`. That switch is documented as covering the page's own scripts, not scripts the app injects; confirm it in the first prototype, because this design depends on it.

| Piece | Where | Why |
| --- | --- | --- |
| `neutralizeActiveElements`, `createEmailDocument` | Rust | Strings, and they must run before parsing |
| `blockRemoteImages`, `containsRemoteImages` | Rust | Strings; the notice needs the answer with no web view |
| `hasOwnColors`, `hasDarkSchemeRule` | Rust | Strings |
| `quoted-text.ts`, `quoted-messages.ts` | Rust | Strings and matching |
| `quoted-html.ts` | Rust, on an HTML5 parser | Uses the DOM tree but never layout or computed style (255-261) |
| `adaptToDarkSurface` | Injected script | Needs computed style and layout |
| `prepareEmailLinks` | Injected script, plus native policy | Works on the parsed document; the native side is the real barrier |
| Height, presses, focus, `innerText` | Injected script | Live document |

**Injected script.** One `WKUserScript`, main frame only, at document end, in its own `WKContentWorld`, reporting through a message handler registered in that world. The page cannot see its functions or the handler. Steps, as in `message-body.tsx:248-298`: force html and body to auto height and hidden overflow; prepare links; adapt colours if asked; report the surface; watch size, `pointerdown` and focus. At document end, not after load, since one slow image can hold load forever (302-308); then once more after load.

**`quoted-html.ts` in Rust.** It uses `closest`, `matches`, `querySelectorAll`, text ranges, `splitText` and `outerHTML`, so it needs a tree that can be edited and written back out (html5ever or similar). Limits to keep: 1,000,000 characters, 50 markers, 300,000 characters of text, depth 12 (78-84; `quoted-text.ts:15-24`). Reuse `tests/quoted-html.test.ts` and `tests/quoted-text.test.ts` as fixtures: AGENTS.md lists this split among the things that must stay tested.

**Pattern differences.** Rust's `regex` crate has no lookahead; `ACTIVE_START_TAG_PATTERN` is the only pattern in these files that uses one, so write that check by hand. JavaScript `\s` includes U+FEFF and Rust's does not. JavaScript string lengths count UTF-16 units.

**Barriers outside the document.** Today the frame is `sandbox="allow-popups allow-same-origin"`. A web view's main document has no such sandbox, so replace it with:

1. A non-persistent data store.
2. A navigation policy that allows the app's own load and cancels everything else.
3. A content rule list that blocks every network load, swapped for one that allows only `https:` images when the reader allows them.
4. No file access: load the string with an `about:blank` base.

### 10.6 Links

- Only `http:` and `https:` open, in the system browser (`main/electron/shell.ts:3-25`). Every other link loses its `href`, so it also loses its underline. SVG links are disarmed. `ping` and `download` are removed (`email-frame.ts:163-196`).
- Main never navigates a frame on a link's behalf (`main/window/create-window.ts`, `installWindowBehavior`). In the port: handle the new-window request, check the scheme again, open it, return no web view.
- No link preview or target tooltip was found in the files read.

### 10.7 Height (`message-body.tsx:75-94`)

The largest of html and body `scrollHeight` and `offsetHeight`, rounded up, plus 1, at least 96. The frame is first set to 0, because a root's scroll height is never below its viewport and a message could otherwise not shrink. In the port a native resize to 0 and back would cross processes and flicker. Measure element boxes with `getBoundingClientRect()` instead, test it against absolutely positioned content, and remember the height per message and width so reopening does not jump.

### 10.8 Keys inside a message (`R/hotkeys/message-frame.ts:38-53`)

With focus in the message, app shortcuts work only if the focused element is the body, the root or a link, and nothing is editable. The injected script reports that as one flag; the web view subclass passes keys to the app when it is set.

---

## 11. Optimistic changes and undo

Source: `R/mail/thread-action-runner.ts:213-287`, `R/mail/pending-thread-changes.ts`, `R/undo/undo-provider.tsx`.

- A change shows at once, everywhere in the window, by laying pending changes over the cached rows at display time. The cached rows are never edited. When the server answers, the pending change is dropped and the cache speaks, so a failure restores by itself.
- Effects (69-117): moving to the Inbox adds INBOX and removes SPAM and TRASH; spam adds SPAM and removes INBOX; trash adds TRASH and removes INBOX; delete removes the row. Places are then predicted by the shared rule (`shared/mailbox-places.ts`), except after a read change, which moves nothing.
- The toast appears with the change. A failure turns the same toast into an error; a partial one adds `N of M conversations could not be updated.`
- The reader closes at once for archive, trash, spam, not spam and delete. A pop-out waits for the server, then closes (`thread-action-runner.ts:239-245`).

**Undo:** one level, 8,000ms, button `Undo`, Mod+Z or `Z`. A newer offer replaces the older toast. It waits for the action's answer and reverses only what succeeded. Fallback error `Could not undo the action`; partial `Could not undo for N conversations`.

| Action | Message (one / several) | After undo (one / several) |
| --- | --- | --- |
| Archive | `Archived conversation` / `Archived conversations` | `Moved conversation back to the inbox` / `Moved conversations back to the inbox` |
| Trash | `Moved conversation to trash` / `Moved conversations to trash` | `Restored the conversation` / `Restored the conversations` |
| Report spam | `Reported conversation as spam` / `Reported conversations as spam` | `Restored the conversation` / `Restored the conversations` |
| Not spam | `Marked conversation as not spam` / `Marked conversations as not spam` | `Moved conversation back to spam` / `Moved conversations back to spam` |
| Add label | `Label added` / `Label added to conversations` | `Label removed again` / `Removed the label from conversations` |
| Remove label | `Label removed` / `Label removed from conversations` | `Label restored` / `Restored the label to conversations` |
| Star | `Starred` / `Starred conversations` | no undo |
| Unstar | `Removed star` / `Removed stars from conversations` | no undo |
| Read | `Marked as read` / `Marked conversations as read` | no undo |
| Unread | `Marked as unread` / `Marked conversations as unread` | no undo |
| Move to Inbox | `Moved conversation to the inbox` | no undo |
| Delete | `Conversation permanently deleted` / `Conversations permanently deleted` | no undo |

Failure texts sit beside each in `R/mail/use-thread-actions.ts:200-513`. They are used only when the engine gives no text of its own.

---

## 12. Context menus

**There is no custom context menu on rows, conversations, labels or links.** Right-click gives only a native text menu, and only on text (`main/window/native-context-menu.ts:13-63`):

- Editable: Undo, Redo, separator, Cut, Copy, Paste, Paste and Match Style, Delete, separator, Select All, each enabled as it applies.
- Selected text: Copy, separator, Select All.
- Anything else: nothing.

This includes the email. WebKit's own menu (Reload, Open Link, Look Up, Share) must therefore be replaced in the web view subclass.

---

## 13. Default keys

Rebindable; central list in `R/hotkeys/commands.ts` (167-292 mailbox, 295-463 conversation, 144-150 app).

- **List:** J or Down, K or Up; Enter, L or O open; Mod+Enter pop out; X check; Mod+A all; H or Esc clear; S or Mod+Shift+L star; M or Mod+Shift+U toggle read; Shift+I read; Shift+U unread; E archive; Mod+L labels; Mod+Shift+J spam; Shift+N not spam; Backspace (Mac), Delete or Mod+D trash; Mod+Shift+K clear search; F5 reload.
- **Conversation:** H or Esc close; J, Down or N next message; K, Up or P previous; L or O toggle; Shift+O all; Shift+J and Shift+K conversations; R or Mod+R reply; A, Shift+R or Mod+Shift+R reply all; F, Mod+Shift+F or Mod+J (Mac) forward; Mod+Shift+C copy; Shift+D colours; Mod+Shift+X discard draft. Star, read, archive, labels, spam and trash as in the list.
- **App:** `/` or Mod+K search; Mod+Z or Z undo.

---

## 14. How this maps to Rune

Signatures copied from the checkout. `el/` = `rune/crates/rune-el/src/el/`, `rune-motion/` = `rune/crates/rune-motion/`. Rows without a full signature name the function only; read it at the cited line.

| Need | Rune | Note |
| --- | --- | --- |
| List | `virtual_rows<S>(self, count: usize, estimated_row_height: f32, key: impl for<'a> Fn(&'a S, usize) -> Cow<'a, str> + 'static, build: impl Fn(&S, usize) -> El + 'static) -> Self` (`rune/crates/rune-el/src/el/virtual_rows/builders.rs:103`) | Measures rows by key and keeps the reader's place on insert (55-57). Needs `.growth(GrowthSpec)` and a `.scroll(..)` parent |
| Overscan | `virtual_overscan(mut self, overscan: f32, edge: f32) -> Self` (300) | Counted in viewports, not rows |
| Row fade | `transition(self, t: Transition) -> Self` with `transition_motion(enter: impl Into<Anim>, exit: impl Into<Anim>)` (`el/motion.rs:461,482`) | Default is a .3s spring fade; pass `Curve::tween(0.16, Easing::cubic(0.42, 0.0, 0.58, 1.0))` for both |
| Row slide | `growth(self, spec: GrowthSpec) -> Self` (`el/growth.rs:16`) with `GrowthSpec { spring: Spring, edge: StreamEdge }` (`el.rs:194-197`) | Takes a spring, not a timed curve; the default edge feathers |
| Timed curves | `Easing::cubic(x1, y1, x2, y2)` (`rune-motion/src/easing.rs:41`); `frame_motion(self, anim: impl Into<Anim>) -> Self` (`el/motion.rs:386`) | `Anim` accepts a timed tween |
| Pinned header | `sticky_top(inset)` (`el/sticky.rs:143`); `virtual_sticky_headers(self, headers: impl IntoIterator<Item = usize>) -> Self` (`builders.rs:556`) | Rune's headers are whole rows; Kisa's heading is part of a row |
| Scroll to row | `scroll_center`, `scroll_into_view` (`el/tx/scroll.rs:262-393`) |  |
| Edge fade | `scroll_edge_fade(width)` (`el/scroll.rs:464`) | Different growth curve from Kisa's 96px |
| Bar blur | `backdrop_blur(blur)` (`el/backdrop.rs:261`) |  |
| System tooltips | `help()` (`el/help.rs:289`) | Fits `title`; Kisa's instant tooltip needs `anchored(key, side, align, gap)` (`el/anchor.rs:107`) |
| Email | `native_view(self, view: &(impl AsHostedNativeView + ?Sized)) -> Self` and `native_view_under(...)` (`el/rare/native_view.rs:142,181`) | The app brings its own `WKWebView`; there is no bundled example (`rune/ELECTRON.md:75`) |

### 14.1 Mail that arrives by itself will not animate by default

Rune plays an entrance or exit only in a commit that the user's input caused. A commit caused by data from a server applies at once, with no fade and no slide (`el/motion.rs:453-461`). Kisa animates both. Every handler that applies engine events to the list (new mail, sync, a rollback after a failure) must call `Tx::animated(&mut self)` (`el/tx.rs:693`). Page loads and scope changes should not.

### 14.2 Day headings

Make each heading its own 32px item in the list, or keep it inside the first row and draw the pinned one as a separate overlay from the formula in section 3. Recommended: the overlay. It keeps row indexes equal to conversation indexes, which selection, painting and paging all rely on, and gives the exact push-up.

### 14.3 Hosting the email view

Two placements are offered:

- `native_view` sits above the canvas. Overlays are cut out of it as a mask, and it is **hidden while a modal is open** (`rune/crates/rune-shell/src/native_view/mod.rs:28-39`), so the email would vanish behind the search bar.
- `native_view_under` sits below the canvas behind a hole. Rune draws over it, and it stays visible, but not clickable, behind a modal (`native_view.rs:148-155`).

**Use `native_view_under`.** The copy buttons, the sticky labels row, tooltips, toasts and the dimmed search overlay all draw over the message, as they do now. The web view must be transparent for messages on the card. It hides inside a rotated, cached or group-isolated layer, so do not fade or cache an ancestor of it. Whether an ancestor's plain `transition` fade counts as such a layer while it runs was not confirmed; test the reader opening and closing.

**Scrolling is the main risk.** A message takes most of the reader, and wheel events over it go to the web view. No wheel forwarding was found in Rune's macOS host code; Rune handles `scrollWheel:` in its own view (`rune/crates/rune-window/src/macos/view.rs:616`). Subclass `WKWebView`, override `scrollWheel:` and pass the event, with its phase and momentum, to Rune's view. Build this first: if it is not smooth, the conversation view needs another design.

---

## 15. Not verified

1. No screenshot comparison was made. Before pixel work, capture reference images from demo mode (`bun run --cwd apps/desktop dev:demo`), with the developer's approval.
2. Whether a removed row in `virtual_rows` stays mounted for its exit fade while its neighbours slide with a timed curve.
3. How WebKit resolves `Canvas`, `CanvasText` and `LinkText` in a transparent dark view. Write explicit colours sampled from the current app instead.
4. Whether WebKit draws `<param>`, and whether it resolves hosts for `dns-prefetch` despite the rename. Check with a network log.
5. That `allowsContentJavaScript = false` still runs injected scripts while the policy is `default-src 'none'`.
6. Where `cid:` images are filled in. The document only hides them (`email-frame.ts:119-121`); the mail-content reader owns that path.
7. Toasts, the composer, the confirm dialog's frame and the sidebar are described only as far as these screens need them.
