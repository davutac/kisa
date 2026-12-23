# 07. Kisa UI: composing, templates, scheduling, and the secondary windows

Visual and behaviour contract for the Rune port. Source of truth: this worktree at `eefa09d2`. Rune reference: rev `d6b9a6262ee1b30900a6e5128bb5462831204e89`.

Everything here was read from source. The Electron app was not run, so rendered pixels were not compared with a screenshot. Section 3.4 is the one part that was executed: the installed Tiptap serializer was run in memory on sample documents.

Path shorthand, used in every citation:

| Short   | Path from the repository root               |
| ------- | ------------------------------------------- |
| `R/`    | `apps/desktop/src/renderer/src/`            |
| `C/`    | `apps/desktop/src/renderer/src/components/` |
| `S/`    | `apps/desktop/src/shared/`                  |
| `M/`    | `apps/desktop/src/main/`                    |
| `rune:` | the Rune checkout                           |

Units are logical px. "12/19.5" is font size / line height. `w500` is font weight. Copy text is in quotes, exactly as shown, including typographic characters (`…`, `’`, `—`, `·`).

## 0. Decisions an implementer must know first

1. **There is no text attachment preview.** Only images and PDFs open a preview (`S/attachments.ts:47-66`). The brief for this document mentions a text viewer. Parity means not building one.
2. **Rune's rich editor does not produce Kisa's HTML or text.** `TextEdit::to_html` writes `<li>a</li>` and `<blockquote>a</blockquote>`; Kisa sends `<li><p>a</p></li>` and `<blockquote><p>a</p></blockquote>`. Write Kisa's own serializer against the fixtures in 3.4.
3. **Rune has no macOS window sheet.** Add account is a sheet today (13.1).
4. **Signature previews and forwarded originals are arbitrary HTML.** They need the same HTML renderer as the message reader.
5. **Undo send is a hold in the engine, not a timer in the UI.** The toast only counts down (5.4).
6. **Opening a stash discards what is in the composer** if it is non-empty (5.3). This is a data-loss path in the current app. Section 14 proposes what to do.

## 1. Shared tokens and controls used on these surfaces

### 1.1 Colors

From `R/assets/main.css:57-103` (light) and `:105-142` (dark). Hex values are computed from the OKLCH source; keep the OKLCH value in code (`rune_core::color::oklch(l, c, h)`, `rune: crates/rune-core/src/color.rs:14`).

| Token | Light | Dark |
| --- | --- | --- |
| background, sidebar | `oklch(0.977 0.002 260)` #f7f7f9 | #101011 |
| foreground | `oklch(0.145 0 0)` #0a0a0a | #e7e7e9 |
| card, popover | `oklch(1 0 0)` #ffffff | `oklch(0.205 0 0)` #171717 |
| card-foreground | foreground | `oklch(0.985 0 0)` #fafafa |
| primary | `oklch(0.205 0 0)` #171717 | `oklch(0.922 0 0)` #e5e5e5 |
| primary-foreground | `oklch(0.985 0 0)` #fafafa | `oklch(0.205 0 0)` #171717 |
| secondary | `oklch(0.928 0.003 260)` #e6e7e9 | `oklch(22.645% 0.00003 271.152)` #1c1c1c |
| muted, accent | `oklch(0.928 0.003 260)` #e6e7e9 | `oklch(0.269 0 0)` #262626 |
| muted-foreground, ring | `oklch(0.49 0 0)` #606060 | #a0a0a5 |
| destructive | `oklch(0.577 0.245 27.325)` #e7000b | `oklch(0.704 0.191 22.216)` #ff6467 |
| border | `oklch(0.922 0 0)` #e5e5e5 | white 5% |
| input | `oklch(0.82 0.006 260)` #c2c4c8 | white 15% |
| sidebar-accent | `oklch(0.936 0.004 260)` #e8eaec | #242426 |
| sidebar-foreground | #3c3c40 | #c1c1c4 |

"input/20" means the token's color at 20% of its own alpha. In dark, input is already 15% white, so input/30 is 4.5% white.

### 1.2 Radii, type, motion

- `--radius` 13.2 (`main.css:68`): sm 7.92, md 10.56, lg 13.2, xl 18.48, 2xl 23.76, 3xl 29.04 (`:37-43`). `full` is a pill.
- UI font Geist Variable; mono Geist Mono Variable (`main.css:53-54`).
- `text-xs/relaxed` 12/19.5. `text-xs` 12/16. `text-sm` 14/20. `text-base` 16/24. `text-lg` 18/28.
- Named motion curve "easeInOut" is `cubic-bezier(0.42, 0, 0.58, 1)` (`R/lib/motion.ts`). CSS transitions without a stated curve use 150ms `cubic-bezier(0.4, 0, 0.2, 1)`.
- `.reduce-animations` removes every animation and transition (`main.css:187-192`). Motion components use a zero duration.

### 1.3 Controls

- **Button** (`C/ui/button.tsx:12-49`): radius 10.56, 12/19.5 w500, 1px transparent border, press scale 0.97 (not on popup triggers), focus ring 2px, disabled opacity 0.5.

| Size | Height | Horizontal padding (icon side) | Icon |
| --- | --- | --- | --- |
| default | 28 | 8 (6) | 14 |
| xs | 20, radius 7.92, 10px text | 8 | 10 |
| sm | 24 | 8 (6) | 12 |
| lg | 32 | 10 (8) | 16 |
| icon / icon-xs / icon-sm / icon-lg | 28 / 20 / 24 / 32 square | 0 | 14 / 10 / 12 / 16 |

- Variants: `default` is primary with hover 80%. `outline` is input/20 (dark input/30), hover input/50. `ghost` hover is muted (dark muted/50). `destructive` is destructive/10 (dark /20) with destructive text, hover /20 (dark /30).
- **Primary footer action** (`R/lib/action-hierarchy.ts`): disabled swaps to secondary background and foreground. Its hotkey hint is primary-foreground/15 behind primary-foreground/70; disabled, muted behind muted-foreground.
- **Quiet destructive**: hover destructive/10 (dark /20) with destructive text.
- **Input** (`C/ui/input.tsx:6-12`): height 28, radius 10.56, input/20 (dark /30), padding 2/8, text 14 below a 768px wide window and 12/19.5 from 768 up. Focus ring 2px. Invalid ring destructive/20 (dark /40), 2px.
- **Popover** (`C/ui/popover.tsx:34-53`): radius 13.2, padding 10, medium shadow, 1px ring foreground/10, offset 4, opacity and scale from 0.95 over 100ms.
- **Dialog** (`C/ui/dialog.tsx:30,53`): max width 384, radius 18.48, padding 16, gap 16, ring foreground/10; backdrop black 80% with 4px blur; opacity and scale 0.95 over 100ms. Confirmations use gap 12 (`C/ui/alert-dialog.tsx:49`). A destructive confirmation focuses Cancel first.
- **Kbd** (`C/ui/kbd.tsx:14`): height 20, min width 20, padding 4, radius 13.2, 10px w500, muted.
- **Tooltip** (`C/ui/tooltip.tsx`): no delay, foreground background with background text, max width 320, radius 10.56, padding 6/12, 10px arrow, 100ms.
- **Toast**: described with Undo send in 5.4.

Icons are Lucide. Names below are Lucide component names.

## 2. New email page

### 2.1 Entry and layout

- Route `/compose`. It redirects to `/` when there is no mail API or no account (`R/routes/compose.tsx`).
- Initial account: the requested account if connected; else the only account; else none selected (`R/mail/composer-account.ts:3-15`). With two or more accounts and no requested one, the user must pick.
- Initial focus: To (`C/mail/new-message/index.tsx:105-129`).
- Page: background color; content padding 4 top, 16 sides, 16 bottom (`C/mail/new-message-shell.tsx:145-166`).
- Card: card color, 1px border, radius 18.48, vertical scrolling inside the card (`C/mail/new-message/new-message-form.tsx:107-112`).
- Rows in order: From (section 7), To/Cc/Bcc (section 6), Subject, message editor, signature, attachments, draft history, formatting toolbar.

| Element | Geometry and type | Source |
| --- | --- | --- |
| Subject row | padding 28 top, 16 sides, 4 bottom | `new-message-form.tsx:135-150` |
| Subject text | 20px, w600, line height 1.375 (27.5), tracking -0.025em (-0.5px), placeholder "Subject" | `new-message-form.tsx:24-25` |
| Subject limit | 998 characters | `S/mail-subject.ts` |
| Message editor | min height 160, fills the rest; placeholder "Write a message", accessible name "Message" | `new-message-form.tsx:151-200` |

### 2.2 Titlebar

- Title "New email", 14/20 w500 (`new-message-titlebar.tsx:147`).
- When editing a scheduled email the title is a breadcrumb (`:63-105`): "Scheduled" as a link (accessible name "Back to Scheduled"), "/" in muted-foreground/70 with 2px side padding, then the subject in w600, truncated, or "Scheduled email" when blank.
- Breadcrumb width rules, by the title's own width: below 176 the word "Scheduled" becomes a 16px `CalendarClockIcon`; below 80 the slash and subject are hidden.
- If the scheduled time passes during editing, a 12px muted status "Send time passed" appears with 6px side padding. Its tooltip: "Send time passed while you were editing. It will send when you save or close." (`:152-173`).

### 2.3 Titlebar actions

Right side, gap 4 (`new-message-footer.tsx:305`).

New email, left to right:

1. **Stash draft**: ghost icon button, `ArchiveIcon`, muted (`:316`).
2. **Stash picker**: shown only when other stashes exist (section 5.5).
3. **Selected time chip**, once a time is picked.
4. **Primary button plus schedule trigger**.

Editing a scheduled email replaces 1 and 2 with:

- Discard: ghost, `Trash2Icon`, quiet destructive; accessible name "Permanently discard scheduled email", tooltip "Discard scheduled email" (`:112-119`).
- Save: ghost, `SaveIcon` and "Save"; tooltip "Save scheduled email"; the word is hidden when the titlebar is narrower than 512 (`:127-137`). Enabled only when the content changed and it can be sent.

Time chip (`:51-84`): height 28, radius 10.56, muted/50 background, padding 8 left and 2 right, gap 6, `CalendarClockIcon` 14, time in 12px w500 tabular foreground. Tooltip is `{time} ({time zone})`. The 20px X clears it ("Clear selected send time"); it is absent for a scheduled edit or while busy. Screen-reader prefix: "Selected send time", "Selected reschedule time" or "Scheduled send time" (`:205-210`).

Primary button (`:143-149`, `:271-295`): padding 10, right corners square.

| State | Label | Accessible name | Icon |
| --- | --- | --- | --- |
| New, no time | "Send" | "Send email" | `SendIcon` |
| New, time picked | "Schedule" | "Schedule email" | `CalendarClockIcon` |
| Scheduled edit, no new time | "Send now" | "Send now" | `SendIcon` |
| Scheduled edit, new time | "Reschedule" | "Reschedule email" | `CalendarClockIcon` |

The hotkey hint sits 8px after the label and is hidden when the titlebar is narrower than 576.

### 2.4 Dropping files

Dropping anywhere on the page attaches, except over the editor, which handles its own drops (`new-message-shell.tsx:23-119`; 4.2). While files are dragged over the page, an overlay fades in over 150ms: inset 8, background/90, 2px dashed border, radius 13.2, a 24px `PaperclipIcon` over "Drop files to attach", muted w500, gap 8 (`:121-142`).

### 2.5 Keys

Bindings are in `R/hotkeys/commands.ts:18-28` and `:466-681`. `Mod` is Command on macOS and Control elsewhere. All are user-remappable.

| Command | Key |
| --- | --- |
| Send / Schedule | Mod+Enter / Mod+Shift+Enter |
| Attach / Clean | Mod+Shift+A / Mod+Shift+E |
| Stash / open stashes | Mod+S / Mod+Shift+P |
| Close / discard | Escape / Mod+D |
| Focus To / Cc / Bcc | Mod+L / Mod+Shift+C or Mod+Shift+L / Mod+Shift+H (macOS also Mod+Alt+B, listed first) |
| Focus subject / message | Mod+J / Mod+Shift+M |
| Use account 1 to 8 | Mod+2 to Mod+9 |

App shortcuts must win over the text field: the key never inserts a character, Mod+Enter never inserts a line break, and Escape goes to an open trigger menu before it closes the page (`R/editor/composer-hotkey-guard.ts`).

## 3. Message editor

### 3.1 Look

- Container: card color, with 1px top and bottom borders and dividers in the _background_ color; the whole editor is 50% opaque when disabled (`C/mail/email-composer.tsx:345-350`).
- Text area: padding 8/16, 14px, line height 1.625 (22.75) (`:222`).
- Content styles (`main.css:245-338`):

| Content | Style |
| --- | --- |
| Consecutive paragraphs | 12px between |
| Lists | 24px left padding |
| Quote | 2px left bar in border color, 12px left padding, muted text |
| Link | primary color, underline offset 0.15em, text cursor |
| Inline code | muted background, radius 4, padding 0.1em 0.3em, system monospace |
| Code block | muted background, radius 6, margin 12 0, padding 12 |
| Rule | 1px top border, margin 12 0 |
| Inline image | radius 6, margin 6 0, max height 384, max width 100%; selected: 2px ring, offset 2 |
| Image that cannot load | muted background, 1px border, min 128 x 40, padding 12, shows the alt text |
| Template variable | muted background and text, radius 5.6, padding 0.8 / 4.8, no wrapping |

### 3.2 Toolbar

`C/mail/email-composer-toolbar.tsx:113-211`. Padding 4/8, gap 2, 28px ghost toggles. Pressed is secondary.

Order: "Bold", "Italic", "Underline", "Strikethrough", "Inline code", "Link", separator, "Bulleted list", "Numbered list", "Quote", "Code block", "Horizontal rule", separator, "Undo", "Redo". Actions (AI, attach) are pushed right with gap 4. Separators are 1 x 16 with 4px side margins.

By toolbar width: below 624 the gap is 0 and buttons are 24; below 364 the first separator becomes a line break and the actions align to the bottom.

**Link popover** (`C/mail/email-composer-link-button.tsx:52-124`): width 320, padding 8, gap 6, opens above. Field placeholder "https://example.com", accessible name "Link address", with "Remove" (existing link) and "Apply" inside. The button is "Link" or "Edit link". Errors: "Enter a link", "Enter a valid link". A bare host gets `https://`.

### 3.3 Editing rules

The schema is Tiptap 3.35.2 StarterKit without headings (`email-composer.tsx:264-287`). A pasted heading becomes a paragraph.

- Typing rules: `- `, `+ ` or `* ` bullets; `1. ` numbers; `> ` quote; three backticks or `~~~` then space or Enter for code; `---`, `___ ` or `*** ` rule; `**bold**`, `__bold__`, `*italic*`, `_italic_`, `~~strike~~`, `` `code` ``. Pasting applies the inline ones too. Typed and pasted URLs become links.
- Editor-level keys come from Tiptap, not the hotkey table: Mod+B, Mod+I, Mod+U, Mod+Shift+S strike, Mod+E code, Mod+Shift+7 numbered, Mod+Shift+8 bulleted, Mod+Shift+B quote, Mod+Alt+C code block, Shift+Enter line break, Tab and Shift+Tab to nest list items, Mod+Z, Mod+Shift+Z and Mod+Y. The app's shortcuts take precedence where they collide.
- Undo depth 100; a pause of 500ms starts a new undo step (`extensions/src/undo-redo/undo-redo.ts:51-52` in Tiptap).
- After any edit, a document whose last block is not a paragraph gets an empty paragraph after it. That paragraph is sent.
- Replacing the content (switching draft, applying a template) clears undo history and puts the caret at the end (`R/editor/reset-history.ts`; `email-composer.tsx:309-337`). A template or variable insertion is its own undo step.

### 3.4 Exact output: fixtures

A message is `{ html: editor.getHTML(), text: editor.getText(), isEmpty }` (`email-composer.tsx:80-86`). These pairs came from running the installed Tiptap 3.35.2 with Kisa's configuration. Use them as golden tests. In the text column `\n` is a line feed.

| Document | HTML | Text |
| --- | --- | --- |
| Empty | `<p></p>` | (empty) |
| Hi, blank line, Bye | `<p>Hi</p><p></p><p>Bye</p>` | `Hi\n\n\n\nBye` |
| Line break | `<p>a<br>b</p>` | `a\nb` |
| Five marks | `<p><strong>b</strong><em>i</em><u>u</u><s>s</s><code>c</code></p>` | `biusc` |
| Stacked marks, any input order | `<p><strong><em><s><u>x</u></s></em></strong></p>` | `x` |
| Bold link | `<p><a target="_blank" rel="noopener noreferrer nofollow" href="https://example.com/?a=1&amp;b=2"><strong>ex</strong></a></p>` | `ex` |
| Nested bullets | `<ul><li><p>a</p></li><li><p>b</p><ul><li><p>c</p></li></ul></li></ul>` | `\n\n\n\na\n\n\n\nb\n\n\n\n\n\nc` |
| Numbered from 3 | `<ol start="3"><li><p>a</p></li></ol>` | `\n\n\n\na` |
| Two-paragraph quote | `<blockquote><p>q1</p><p>q2</p></blockquote>` | `\n\nq1\n\nq2` |
| Code block | `<pre><code>x &lt; 1` newline `y</code></pre>` | `x < 1\ny` |
| Rule between | `<p>a</p><hr><p>b</p>` | `a\n\n\n\nb` |
| Rule inserted at the end | `<p>a</p><hr><p></p>` | `a\n\n\n\n` |
| Quote toggled on the only line | `<blockquote><p>a</p></blockquote><p></p>` | `\n\na\n\n` |
| Special characters | `<p>a &amp; b &lt;c&gt; "q" &nbsp;z</p>` | `a & b <c> "q"  z` (one is U+00A0) |

What this means for the serializer:

- Mark nesting from outside in: link, bold, italic, strike, underline. Inline code excludes other marks.
- Text gets two line feeds before every block node except the very first at position zero, _including wrapper nodes_ such as lists, list items and quotes. Bullets, numbers, quote marks and link addresses are not written. That is the current plain-text part, odd as it looks; do not improve it silently.
- A template variable or inline image writes its own text (4.2, 8.4).

### 3.5 Rune's editor against this

`TextEdit` (`rune: crates/rune-edit/src/lib.rs`) already has marks (`Mark::{Bold, Italic, Underline, Strike, Code, Link, Pill, Color}`, `rune: crates/rune-edit/src/model.rs`), blocks (`Block::{Paragraph, Bullet(u8), Numbered(u8), Quote, Code, Heading(u8), Rule}`, `rune: crates/rune-text-types/src/block.rs:11-26`), atomic pills, undo, IME and HTML paste. It stores one block kind per line, so it cannot hold:

- a list inside a quote, a quote inside a list item, or two paragraphs in one list item;
- a numbered list's starting number;
- a paragraph boundary inside one quote as distinct from two quotes.

Recommendation: use `TextEdit` with inline images and variables as `Mark::Pill` (`El::pill_inline_image` draws images). Serialize `paragraphs()` and marks with Kisa's own function, merging adjacent `Quote` lines into one `<blockquote>`. When loading a draft or template with a structure the model cannot hold, flatten it on load. Section 14 lists this as a decision for the user, since drafts written in the Electron app could lose nesting.

## 4. Attachments and inline images

### 4.1 Tray

`C/mail/outgoing-attachments.tsx:107-146`. Between editor and toolbar; hidden when empty.

- Tray: padding 8/16, gap 6, wraps, max height 104 then scrolls.
- Pill: height 24, max width 256, radius 7.92, 1px border, card color, 12px w500 in foreground/80; `PaperclipIcon` 12; name truncates; size in 10px w600 tabular after a 1px divider with 6px padding; remove button 16 with a 10px `XIcon`, hover foreground/10.
- Enter and leave: opacity, scale 0.96 and x -4 over 160ms easeInOut; neighbours slide into place.

Attach opens the native file picker (multiple). The total limit is 25 MB over all files, inline images included: "Attachments can total up to 25 MB" and the whole selection is refused (`C/mail/use-outgoing-attachments.ts:150-153`). Other failures: the error's own message or "Could not attach files" (`:164`).

### 4.2 Inline images

Dropping files _on the editor_ (`email-composer.tsx:93-142`, `:225-252`):

- GIF, JPEG, PNG and WebP up to 2 MiB each, 8 MiB in total, are inserted at the drop point. Everything else goes to the tray.
- If the document changed while files were being read, the images are attached instead of inserted. If the draft changed, they are dropped.
- Content id: `{uuid}@inline.kisa.email`.
- HTML: `<img alt="{filename}" src="cid:{content id}">`. Text: `[Image: {filename}]` (`C/mail/composer-inline-images.ts:130-144`).
- Deleting the image from the text removes it from the send. Preview failure: "Could not load inline image preview" (`use-outgoing-attachments.ts:342`).

Pasting an image from the clipboard has no handler, so nothing is inserted. Keep that.

Rune: `El::on_drop_files` plus `Tx::drop_point` give paths and position; `Tx::open_files` gives the picker (`rune: crates/rune-el/src/el/drop.rs:476`, `rune: crates/rune-el/src/file_dialog/tx.rs:132`).

## 5. Draft, stash, send and undo states

### 5.1 New email conditions

`C/mail/new-message/use-new-message-workspace.ts`:

- `isBusy` = cleaning, checking attachments, leaving, scheduling or sending (`:239-245`).
- `canStash` = not a scheduled edit, draft non-empty, not busy (`:249`).
- `canSend` = no invalid recipient text, an account, at least one To address, non-blank subject, non-empty body, not busy (`:252-259`).

### 5.2 Leaving

`:468-501` and `new-message-leave.ts`:

| State | Result |
| --- | --- |
| Busy | Stays open |
| Empty | Closes |
| Has content | Saves, toast "Draft stashed", closes; on failure stays, "Could not save draft" |
| Scheduled edit, unchanged | Closes, original stays queued |
| Scheduled edit, changed | "Discard unsaved changes?" / "Your unsaved edits will be lost. The original scheduled email will remain queued." / "Discard changes" / "Keep editing" |

This applies to every way out, including clicking the sidebar. There is no autosave while writing a new email: a crash loses unstashed text.

Discard (Mod+D) on non-empty content asks "Discard this email?" / "This email will not be kept in Stash." / "Discard" / "Keep editing" (`:504-528`).

### 5.3 Stash

- Stashing is immediate: the draft moves to the list, a blank draft with the same account and its signature replaces it, focus stays in the same field. Then it saves: "Draft stashed". On failure the stash is removed and, if the composer is still empty, the draft comes back (`:418-459`).
- Mod+S: content stashes; empty with stashes opens the picker; otherwise nothing (`R/mail/mail-draft.ts:95-104`).
- Opening a stash replaces the composer and removes the stash. **It does not save the current content first** (`:561-576`).
- Focus after opening: the first unfinished of To, Subject, Message (`R/mail/mail-draft.ts:73-85`).
- Deleting asks "Discard this stash?" / "This stashed email will be deleted." / "Discard" / "Keep stash", then "Stash discarded" (`:535-559`).
- Saves run one at a time in order. Errors: "Could not load stashed drafts" (`:299`), "Could not save draft", "Could not update stashes" (`new-message-draft-persistence.ts:52`, `:84`).

### 5.4 Sending and Undo send

Setting "Undo send": Off, 5, 10, 20 or 30 seconds; default 10.

```text
compose --send--> prepare attachments --(refused)--> compose
   | undo off: send now --> ok: remove draft, outcome toast, close
   |                    --> error: toast, stay open
   ` undo on: save draft --> page closes --> HELD (engine)
        HELD --Undo--> draft back, "Sending undone"
        HELD --delay ends--> SENDING --> ok: draft removed, outcome toast
                                     --> error: draft kept, "Message not sent"
```

- Request: account, attachments, to, cc, bcc, subject, body `{html, text}`, optional signature (`:671-684`).
- A draft is hidden from Stash and the conversation while held. The first of "send" and "cancel" wins. A second send of the same draft: "This message is already being sent". Only the sending window can undo: "Only the window that sent this message can undo it" (`M/mail/held-sends.ts:68`, `:134`).
- Quitting sends everything held. Holds are not persisted; after a crash the draft is in Stash and was not sent.

Toast (`R/mail/undo-send.ts:45-130`, `R/undo/undo-provider.tsx`):

- Caption "Sending to {name or address}" with " +N" for the others across To, Cc and Bcc. Below it the subject, or "No subject". Action "Undo". Mod+Z also undoes while the offer stands.
- A new offer replaces the old one; the older message can then no longer be undone.
- Sent: "Message sent", or in a warning "Message sent, but the server refused {addresses}" (`R/mail/send-outcome.ts`).
- Failed: "Message not sent" / "{error}. {where it is}" with "Open"; stays until dismissed. Where: "It is in Stash." or "Your reply is back in the conversation."
- Undone: "Sending undone". Too late: "Too late to undo: the message is on its way".
- After undoing a new email: an empty or new composer reopens it; if something else is being written it goes to Stash with "Sending undone. The email is in Stash." (`:580-600`).

Toast visuals (`C/ui/toast.tsx`): 356 wide, 24 from right and bottom, popover color, 1px border, radius 13.2, padding 16, 13px, large shadow. Enters from 100% below over 400ms ease-out. Older toasts sit 14px higher and 5% smaller each; hovering the stack spreads them with 14px gaps. For Undo send, a foreground/6 fill grows from the left, linearly, over the delay (`main.css:203-210`), and the remaining seconds roll down in 22px w500 mono, min width 28; at zero a 24px spinner replaces them. The caption is 10.5px w600 uppercase, muted; the subject below is w500. Rune's kit has `RollingText` for the digits (`rune: crates/rune-kit-core/src/containers/rolling_text.rs`); its spring differs from the current NumberFlow curve and should be compared by eye.

### 5.5 Stash picker

`C/mail/new-message-stash-picker.tsx`. Trigger: secondary, height 28, `ArchiveIcon`, "Stash", count badge. Popover: width 320, no padding, aligned to the end.

- Search placeholder "Search stashes"; nothing found: "No stash answers to that name."
- Row: padding 6; subject w500 or "No subject"; body preview in 12px foreground/80; then `{first To} · {account} · {date}` in 12px muted, using "No recipient" and "No account".
- A 24px trash button ("Discard stash") fades in on hover or highlight.
- Footer: card color, 1px top border at 40%, padding 8/12, gap 12, 10px muted: "↑↓ navigate", "↵ open", "{key} discard", "esc close".

### 5.6 Reply drafts

`C/mail/reply-area/reply-draft-persistence.ts`, `use-reply-workspace.ts:194-196`. Unlike a new email, a reply autosaves 450ms after the last change, only if its content changed. Closing saves it; closing an empty one deletes it. If the draft is removed elsewhere, the composer closes.

After an immediate send the draft is deleted; if that fails: "Message sent, but its local draft could not be removed" (`:337`).

## 6. Recipients

`C/mail/email-recipient-fields.tsx`, `C/mail/email-address-input.tsx`.

- Row: min height 40, 1px bottom border, 16px side padding (`:204`). Label column 40, 12/19.5 w500 muted: "To", "Cc", "Bcc".
- "Cc" and "Bcc" buttons sit at the end of the To row: ghost when hidden, secondary when shown. Pressing one with addresses focuses it; pressing an empty visible one hides it.
- Chip: height 24, max width 256, pill, secondary color, 12px w500, padding 10 left and 6 right, 14px round remove button.

**Suggestions.** From the conversation's participants and the correspondent index, without the sending account and addresses already chosen, at most 8 (`R/mail/address.ts:102-127`). Ranking (`S/address-match.ts:10-108`): exact 5, prefix 4, start of a word 3, contains 2, letters in order 1. Word breaks are space, `-`, `.`, `@`, `_`, `+`. A name match never beats an address prefix. Ties keep their order. List: min width 256; name w500, then the address in muted.

**Inline hint.** When typing narrows to a highlighted suggestion that isn't simply what was typed: a 12px `ArrowRightIcon` and the address at 60% opacity, then a "Tab" key (`:310-317`).

| Key | Result |
| --- | --- |
| Tab | Accepts the hinted address; without one, moves on |
| Enter | Accepts the highlighted suggestion, unless a complete address was typed that the suggestion does not extend |
| `,` `;` Space | Adds the typed address |
| Leaving the field | Adds it |
| Send | Adds it first; invalid text blocks sending |

Pasted text splits on commas, semicolons and line breaks. Invalid text stays, with a destructive `CircleAlertIcon` (tooltip "Invalid email address") and an X (tooltip "Clear", accessible name "Clear invalid email address") (`:343-358`). `Name <address>` is accepted (`R/mail/address.ts:12-37`).

## 7. From picker

`C/accounts/account-picker.tsx:92-157`.

- Row: min height 40, 1px bottom border, padding 4/16. "From" uses the 40px label column.
- One pill per account: 28px circle with a 14px provider icon. The selected pill widens to show its name (padding 6 left, 10 right): width and opacity over 220ms easeInOut. The strip scrolls sideways without a scrollbar.
- Tooltip below: name, address at 70% opacity, hotkey hint.
- Changing the account swaps the signature, unless the user removed it (`use-new-message-workspace.ts:364-375`).
- Disabled while editing a scheduled email.
- In templates there is a first option with `ShuffleIcon`: "Keep current account" / "Use the account selected in New email".
- Provider icons: Apple (inverted in dark), Gmail, Outlook SVGs; otherwise `UserRoundIcon`.

## 8. Signature

### 8.1 Composer block

`C/mail/composer-signature-block.tsx:42-84`.

- Block: padding 10/16, the rendered signature in an isolated frame at 14px / 1.5 system font, minimum height 20 (`C/mail/signature-preview-frame.tsx:15-48`). Dark mode recolors it as messages are.
- Remove: 24px button, 6 from top, 8 from right, 14px `XIcon`, fades in on hover or focus: "Remove signature from this email".
- After removal: a 24px ghost "Add signature" with a 12px `PlusIcon`, padding 6/16.
- It is not editable in the composer. Replies include it only when the account's signature is set to (`S/email-signature.ts:403-408`).

### 8.2 Joining at send

The engine joins it: the signature's account must match ("The signature does not match its account"), then `stitchEmailSignature(body, signature)`; a signature image becomes an inline attachment (`M/mail/engine/mail-ipc.ts:467-500`). It goes after the written text and _before_ a reply's quote.

`S/email-signature-render.ts:455-470`: HTML is `body.trimEnd() + signature.trim()`; text is `body.trimEnd()`, a blank line, `signature.trimEnd()`. A blank signature changes nothing.

### 8.3 Signature markup

- Wrapper: `<div data-kisa-signature="true" style="margin-top:16px;">…</div>`.
- Free-form text starts with `-- ` and a line feed unless already there (`:340-351`).
- Structured layouts "split", "stacked" and "minimal" are the exact tables in `:353-399`. Copy those strings; do not rebuild them. Detail rows: `:228-275`. Plain text: `:277-323`. Colors #6b7280, #d4d4d8, #a1a1aa and the font stack: `:15-22`.

## 9. Reply area

`C/mail/reply-area/index.tsx:153-299`. Sits in the conversation under the message it answers.

- Card: card color, 1px border, radius 18.48, 12 above.
- Header: min height 40, padding 8/16, gap 6, bottom border, 12px muted: "Replying to {name}" or "Forwarding message from {name}", "·", the detailed date. On the right a 24px `ChevronDownIcon`: "Close and keep draft".
- Then recipients, the editor (min height 192) and the footer. There is no From picker and no Subject.
- Placeholder "Write a reply" or "Add a message".
- Footer: padding 8, space between. Left: 32px ghost trash, "Discard draft", confirming "Discard this draft?" / "This draft will be permanently deleted." / "Discard" / "Keep draft" (`C/mail/discard-reply-button.tsx:23-40`). Right: pill Send, height 32, `SendIcon`, "Send" and the hint; while sending, a spinner and "Sending…".
- `canSend` is only non-empty body and not busy (`use-reply-workspace.ts:449`). An empty recipient list fails in the engine: "Add at least one recipient before sending" (`M/mail/engine/mail-send.ts:81-86`).
- Recipients (`R/mail/reply-recipients.ts`): Reply uses Reply-To, else From, without the own address, falling back to the original To. Reply all adds To and Cc without duplicates. Forward starts empty.
- Keys: Mod+Enter send, Mod+Shift+A attach, Mod+Shift+G create reply, Mod+Shift+E clean, Escape close, Mod+Shift+X discard.

**Forward** adds under the editor (`C/mail/forwarded-message.tsx:25-65`): a 28px outline `EllipsisIcon` button in an 8/16 padded row, "Show forwarded message" / "Hide forwarded message". It reveals a 14/20 block with 16 padding: "---------- Forwarded message ---------" muted, then From, Date, Subject, To and Cc in two columns with w500 labels, then the original. The original's attachments are listed below and sent again.

**Closed draft bar** (`C/mail/thread-draft-actions.tsx:12-69`): 12 above, padding 8, card, border, radius 18.48. Trash on the left; on the right a pill "Continue reply", "Continue reply all" or "Continue forwarding" with `ReplyIcon`, `ReplyAllIcon` or `ForwardIcon`. If the message is gone: "The original message for this draft is unavailable."

### 9.1 Quote added at send

`M/mail/engine/outgoing-message.ts:385-433`. The user never sees or edits it. Dates use US English, medium date and short time, in the local time zone.

Reply HTML and text:

```text
{html}<div><br></div><div class="gmail_quote"><div class="gmail_attr">On {date}, {from} wrote:<br></div><blockquote class="gmail_quote">{original html}</blockquote></div>

{text}\n\nOn {date}, {from} wrote:\n> {each original line}
```

Forward HTML and text (To and Cc only when present; header lines are escaped):

```text
{html}<div><br></div><div class="gmail_quote">---------- Forwarded message ---------<br>From: …<br>Date: …<br>Subject: …<br>To: …<br>Cc: …<br><br>{original html}</div>

{text}\n\n---------- Forwarded message ---------\nFrom: …\nDate: …\nSubject: …\nTo: …\nCc: …\n\n{original text}
```

Subject gains "Re: " or "Fwd: " unless it already starts with "Re:" or "Fwd:" in any case. The `{date}` space before AM or PM may be U+202F in current ICU data; pin it with a test.

### 9.2 MIME

`outgoing-message.ts:206-312`: `multipart/alternative` (text, then HTML, base64, 76 columns), inside `multipart/related` when the HTML references `cid:` images, inside `multipart/mixed` when there are other attachments. Bcc appears only in the Sent copy. The mail-engine document owns the rest.

## 10. AI writing

### 10.1 Buttons

`C/mail/ai-composer-button.tsx:63-111`. New email: "Clean" (`SparklesIcon`, "Cleaning…"). Reply: "Create reply" (`MessageSquarePlusIcon`, "Creating…") and "Clean", grouped. Forward: "Clean".

- The `ai` button variant (`C/ui/button.tsx:12-49`): a conic gradient border, primary to secondary to accent to primary, turning once every 5s linearly; the card color fills it 1px in; an 8px glow of primary at 8%. Hover: 12px at 14%. Disabled: no gradient or glow. Grouped buttons are ghost. Rune: `El::conic_gradient` with `El::live_conic_angle` (`rune: docs/api-index.md:186`, `:446`).
- Tooltip above: label and hint, then the model at 70% opacity: "{provider} · {model} · {reasoning}", "Loading AI provider…" or "Choose an AI provider in Settings" (`R/hooks/use-ai-model-selection.ts:37`).

### 10.2 Create reply

Popover 320 wide, gap 8 (`C/mail/reply-area/create-reply-form.tsx:33-57`). Title "Create reply". "Tell Kisa what the reply should say, or leave this blank to use the conversation context." Text area: min height 96, max 40% of the window, "For example: Say Tuesday works and ask what time suits them." Button "Create", full width, height 24. Mod+Enter submits. Maximum 4,000 characters of instructions.

Results: "Reply created", "Could not create reply", "Could not update the reply draft".

### 10.3 Clean history

`C/mail/clean-draft-history.ts`, `use-clean-draft-history.ts`, `clean-draft-history-strip.tsx`.

- The first Clean creates "Original" and "#1 Clean", shown while working as "#1 Cleaning…" with a spinner. Later ones are "#2 Clean" and so on. Several may run at once.
- A finished version applies itself only if it is the newest request, the selection hasn't changed, and the draft hasn't. Otherwise: "Clean version ready" (`use-clean-draft-history.ts:146`).
- Selecting a version replaces body and subject. Editing away from it deselects it. Removing the selected one selects the ready version before it. When only "Original" is left, the strip disappears.
- Strip: padding 4/8, scrolls sideways with faded edges, 24px toggles each joined to a 24px X. Enter and leave: opacity, scale 0.96, x -4 over 160ms. Arrow keys move focus without selecting.
- New email messages: "Draft cleaned up", "Could not clean up the draft", "Could not update the email draft" (`use-new-message-clean-history.ts:12-16`). Reply: "Reply cleaned up", "Could not clean up reply" (`use-reply-clean-history.ts:12-13`).
- Clean needs a model and some subject or body. The body limit is 200,000 characters (`S/ipc/ai.ts`).

## 11. Scheduling

### 11.1 Menu and dialog

`C/mail/schedule-send-menu.tsx`. The trigger is a 28px secondary `CalendarClockIcon` joined to the send button by a 1px gap; accessible name "Schedule send" or "Selected send time: {time}".

Menu: width 256, opens above, aligned to the end. Heading "Schedule send"; three presets with the resolved time in muted below; a separator; `CalendarClockIcon` "Pick date & time". Presets are recalculated on opening (`R/scheduled/schedule-time.ts:45-67`): "Tomorrow morning at 08:00", "Tomorrow afternoon at 13:00", "next Monday at 08:00" (a week later when today is Monday).

Dialog (`:106-192`): max width 384. "Pick date and time". "The email will use one fixed instant. Times are shown in {time zone}." Date and Time side by side, the second 112 wide, gap 12. "Cancel", and "Use this time" with the calendar icon. The initial value is 30 minutes from now rounded up to a half hour. Focus starts on the first time segment.

Errors, 12/19.5 destructive (`schedule-time.ts:90-153`): "Choose a date", "Choose a valid time", "That time does not exist in your current timezone", "That time occurs twice in your current timezone; choose another time", "Choose a time in the future".

Choosing a time does not schedule; it sets the chip and turns Send into Schedule. Scheduling: "Email scheduled" with the time (`use-scheduled-composer.ts:209`), or "Could not schedule email".

Date display is the system locale's medium date and short time. Date picker: 24px cells, radius 10.56, heading 14 w500, single-letter weekdays 12.8 muted, days 12; selected is primary, today and hover muted, disabled at 50% (`C/ui/date-picker.tsx`). Rune's headless `DatePicker`, `DateField` and `TimeField` cover the behavior (`rune: crates/rune-headless/src/date_time/`).

### 11.2 Editing a scheduled email

`use-scheduled-composer.ts:60-215`. The From account is fixed.

| Action | Result |
| --- | --- |
| Save | "Scheduled email saved"; or "Could not save scheduled email" |
| Send now | "Sending…"; or "Could not send message" |
| Reschedule | "Rescheduled for {time}"; or "Could not reschedule email" |
| Discard | "Discard scheduled email?" / "This permanently deletes the scheduled email and its draft. This cannot be undone." / "Discard email" / "Keep scheduled"; then "Scheduled email discarded" |

If delivery was uncertain, sending or rescheduling first asks "Delivery could not be confirmed" / "This email may already have been sent. Check Sent first; continuing can create a duplicate." / "Send again" or "Reschedule" / "Keep scheduled" (`:83-93`).

### 11.3 Scheduled page

`R/routes/scheduled/route.tsx`, `-components/scheduled-mail-row.tsx`, `R/scheduled/scheduled-mail-view.ts`.

- Title "Scheduled", or "Scheduled · {account}" with the account muted, w400.
- Order: needs attention first, then by send time, account, draft (`scheduled-mail-view.ts:40-53`). 50 per page, more at the last row ("Loading more…"). Estimated row height 105.
- Empty: `CalendarClockIcon`, "No scheduled emails", "Choose Schedule send from a new email." Loading: "Loading scheduled emails…".
- Error bar: 16 from the left, right and bottom, radius 10.56, padding 8/12, popover color, small shadow, destructive text, "Try again".

Row (`scheduled-mail-row.tsx:181-264`): padding 12/16, gap 2, bottom border at 60%.

1. "To" muted, then "{first} +{N}" or "No recipient", 13/20 w500; the account chip (11px, 12px icon, at most 35%); send time 12 muted on the right, with the exact time and zone in a tooltip.
2. Subject 14/20 in foreground/85, or "No subject".
3. One line of body, 13/20 muted; then attachments.
4. A notice when needed: 12px, 4 above, 14px icon.

Selected: foreground/7 with a 2px foreground/65 bar on the left. Hover: foreground/4. On hover or selection a 48px column slides in from the right (260ms) and its buttons fade in (180ms after 50ms): `ArchiveRestoreIcon` to cancel, `Trash2Icon` to discard (`C/mail/mail-row.tsx:14-130`). Attention rows use the card color mixed 95:5 with destructive in OKLCH, and destructive notice text. Rows fade over 160ms and move over 240ms.

| Reason | Notice (`scheduled-mail-view.ts:20-38`) |
| --- | --- |
| `account-action-required` | "Sign in again before this email can be sent" |
| `attachment-changed` | "An attachment changed after it was scheduled" |
| `attachment-invalid` | "An attachment is no longer available" |
| `attachment-missing` | "An attachment is missing" |
| `attachment-too-large` | "The attachments are too large" |
| `delivery-rejected` | "The mail server rejected this email" |
| `message-invalid` | "Review the message before sending" |
| `outcome-unknown` | "Delivery could not be confirmed; check Sent" |
| `rate-limit-exhausted` | "Not sent after repeated tries; the mail server was unreachable or asked Kisa to wait" |
| none given | "Review this email before sending" |

Other notices: "Sending…", "Retrying delivery", "Retrying · next attempt: {date}".

Keys: J or Down, K or Up; L, Enter or O opens; H or Escape closes; Mod+S cancels; Mod+D discards; F5 reloads.

Opening lays the editor over the list, which stays mounted with its scroll position; closing returns focus to the row. Messages: "Schedule canceled. Draft moved to Stash.", "Could not cancel scheduled email", "Scheduled email discarded." (with a full stop here, without one in 11.2), "Could not discard scheduled email", "Could not open scheduled email", "That scheduled email is no longer available", "Could not load scheduled emails", "Could not load more scheduled emails". Background results: "Scheduled email sent", "Scheduled email needs attention" (`R/scheduled/scheduled-mail-outcome.ts:21-23`).

Delivery states are scheduled, preparing, sending, sent and attention. Retry timing belongs to `docs/architecture/scheduled-mail.md` and the engine document.

## 12. Templates

`R/routes/templates/`, `R/templates/`, `S/template-variables/`.

### 12.1 Layout

- List left, card right. The card: margins 4 top, 16 sides and bottom, card color, border, radius 18.48 (`route.tsx:26-38`). With no templates the list is hidden.
- Titlebar "Templates": a ghost `PlusIcon`; a 12px muted status "Adding…", "Saving…" or "Unsaved changes"; the primary "Add" or "Save" with `SaveIcon` and hint, enabled only when changed (`-components/templates-titlebar.tsx:36-110`).

**List** (`templates-sidebar.tsx:53-147`): width 31%, between 168 and 256. Search: height 32, 13px, "Search templates", hint hidden below 208. Rows: padding 8, radius 10.56, gap 2; name 13px (w500 when selected); summary 12 muted, which is the subject, else the first 100 characters of the body, else "Empty template". Hover sidebar-accent/65, selected sidebar-accent. "Loading templates…", "No matching templates.", footer "Type / in a new email".

**Editor** (`template-editor.tsx:77-183`): header padding 12 top, right and bottom, 16 left; name 18px w600, height 32, "Template name"; "Delete template" on the right. Then From with "Keep current account", recipients, a 40px Subject row with a single-line rich field and a `BracesIcon` button, and the body, "Write the template body".

Empty: "Select a template" / "Choose a template to edit or create a new one."; or "No templates yet" / "Save a message here, then type / in a new email to insert it." with "New template".

### 12.2 Saving

- Names are required and unique ignoring case and accents: "Name is required", "Name must be unique" (`template-draft.ts:102`).
- "Template saved", "Could not save template", "Template deleted", "Could not delete template".
- Delete: "Delete template?", the name, "The template will be permanently deleted. This action cannot be undone.", "Delete forever", "Cancel".
- Leaving changes: "Discard unsaved changes?", the name or "Untitled template", "Your unsaved changes will be lost.", "Discard changes", "Keep editing".
- An unchanged editor follows changes made elsewhere; a changed one keeps its text (`use-template-workspace.tsx:70-95`).
- Keys: Mod+Shift+N new, Mod+F search, Mod+Shift+] and Mod+Shift+[ next and previous, Mod+S save, Mod+D delete.

### 12.3 Slash menu

In a new email's body only (`R/templates/template-slash-command.tsx:107-121`). `/` at the start of a paragraph or after a space opens it. At most 8, names starting with the query first. Min width 224, max height 160; name 14 w500, subject 12 muted, max 288. "No template answers to that name." Escape dismisses it for that `/`.

Choosing one removes the typed query, resolves variables, then replaces account (if the template sets one still connected), To, Cc, Bcc, subject and body. Attachments stay. The signature follows the account (`use-new-message-workspace.ts:377-416`). If a variable fails nothing is replaced: "Subject: {error}" or "Body: {error}" (`email-composer.tsx:144-182`). The typed `/query` is already gone by then.

### 12.4 Variables

Syntax `{{name}}` or `{{name:format}}`. In HTML: `<span class="template-variable" data-template-variable="{expr}">{{expr}}</span>`. Typing or pasting `{{…}}` makes a chip.

| Expression | Label | Description |
| --- | --- | --- |
| `date` | "Date" | "Localized date" |
| `date:dd.MM.yyyy` | "Date with format" | "Example; type any valid date-fns format" |
| `time` | "Time" | "Localized time" |
| `time:HH:mm` | "Time with format" | same example text |
| `datetime` | "Date and time" | "Localized date and time" |
| `datetime:yyyy-MM-dd HH:mm` | "Date and time with format" | same example text |
| `account.email` | "Account email" | "Account selected when the template is applied" |
| `account.name` | "Account name" | "Display name of the account selected when the template is applied" |
| `to.email` | "To email" | "Available when there is exactly one To recipient" |

- With no value yet, the picker shows "Current account when applied", "Current account name when applied" or "Requires one To recipient".
- Formats are date-fns patterns of at most 64 characters: "Date format cannot be empty", "Date format is too long", "Unsupported date format".
- Parse errors: "Unexpected template variable closing braces", "Unclosed template variable", "Nested template variables are not supported" (`index.ts:27-75`), "Unknown template variable: {name}" (`registry.ts:91`), "account.email does not support a format".
- Picker (`R/templates/template-variable-picker.tsx:67-190`): a dialog 16 below the titlebar, max width 576; "Search variables"; groups "Date and time" and "Composer"; each row has the label w500, the code and description at 10px, and on the right "PREVIEW" (9px) over the current value. "No variable answers to that name."

## 13. Secondary windows

All have a hidden titlebar, a 42px strip and native controls (`S/window-chrome.ts:1-6`).

### 13.1 Add account

`R/account-setup/account-setup-app.tsx`, `account-setup-form.ts`, `M/auth/account-setup-window.ts:160-232`.

- 440 x 600, not resizable, title "Add account — Kisa" or "Sign in again — Kisa". Modal to the main window. On macOS it is a sheet sliding from 42px below the top, with no strip and 24 top padding; elsewhere a window with the strip and 8 top padding. Escape closes. Opening it again focuses it.
- Body padding 24 sides and 16 bottom; footer 12/24 with a top border, gap 8, 32px buttons.

**Step 1.** "Add account" 16 w500; "Choose your mail provider." 12/19.5 muted, 4 below; 20 before the list. Buttons: gap 8, padding 10/12, inner gap 12, a 20px icon, name 14 w500, description 12 muted, `ChevronRightIcon`.

| Name | Description |
| --- | --- |
| "Gmail" | "Gmail and Google Workspace" |
| "Apple" | "iCloud Mail" |
| "Outlook" | "Outlook.com, Hotmail and Microsoft 365"; disabled: "This build of Kisa can’t sign in to Microsoft accounts." |
| "Other" | "Any other provider with IMAP" |

**Step 2** slides in from the right 8px with a fade over 150ms; Back slides from the left. "Back" on the left; "Cancel" and the submit button on the right.

| Provider | Title | Description | Password label and help |
| --- | --- | --- | --- |
| Gmail | "Add Gmail account" | "Kisa signs in to Gmail with an app password." | "App password". "Your Google password won’t work, and app passwords need 2-Step Verification." Link "Create an app password" |
| iCloud | "Add iCloud account" | "Kisa signs in to iCloud Mail with an app-specific password." | "App-specific password". "Your Apple Account password won’t work." Link "Create an app-specific password" |
| Outlook | "Add Outlook account" | "Kisa signs in to Outlook through Microsoft, in your browser." | none |
| Other | "Add IMAP account" | "Sign in with an app password and your mail provider's server settings. Kisa checks them before saving." | "App password". "Use an app password if your provider offers one." |

- "Name": focused first, "Optional. The name people see on mail you send." "Email address": placeholder name@example.com. A consumer Outlook address adds "Kisa needs IMAP, which Outlook.com has off by default." with the link "Turn on IMAP".
- Other adds "Incoming mail (IMAP)" and "Outgoing mail (SMTP)": Server, Port (96 wide), Security ("SSL/TLS", "STARTTLS"). Defaults 993 SSL/TLS and 587 STARTTLS. Changing security moves the port between 993 and 143, or 465 and 587, only if it was the default.
- Submit: "Sign in" or "Sign in with Microsoft". Working: a spinner with "Signing in…" or "Waiting for Microsoft…", fields read-only. Cancelling a Microsoft sign-in stops only that and shows no error. Success closes the window and focuses the main one.
- Links open only from a fixed list (`S/mail-account-presets.ts:35`, `:44`, `:122`).

**Sign in again.** Title "Sign in again". Description "Enter a new app password for {email}. Kisa keeps the account's mail and settings." or "Sign in to {email} with Microsoft, in your browser. Kisa keeps the account's mail." Only the password is asked, and it is focused; the address is shown read-only. No Back.

**Checks before sending** (first problem only, focused, shown after the first attempt, `account-setup-form.ts:158-315`):

- "Keep the name to 128 characters or fewer."
- "Remove tabs and line breaks from the name."
- "Enter your email address."
- "This is a Gmail address. Go back and choose Gmail." Also "an iCloud address … Apple" and "a Microsoft address … Outlook".
- "Enter an iCloud address, such as name@icloud.com. For another domain, go back and choose Other."
- "Enter the app password." or, signing in again, "Enter the new app password."
- "Enter the {incoming or outgoing} server's host name.", "Enter the {incoming or outgoing} server's port, from 1 to 65535."
- "Microsoft’s servers take no passwords. Go back and choose Outlook."

**Errors from signing in** appear in a destructive alert, 16 above, fading and rising 4px over 150ms. The full fixed lists are `PASSWORD_ACCOUNT_MESSAGES` (`M/auth/password-account.ts:32-64`, 21 messages) and `MICROSOFT_ACCOUNT_MESSAGES` (`M/auth/microsoft-account.ts:29-50`, 15 messages). Port both constants verbatim. The Gmail All Mail message is "Gmail is not showing All Mail to Kisa, and that is where this account's mail is read from. In Gmail's settings, open Labels and turn on "Show in IMAP" for All Mail. Then try again." (`packages/mail/src/dialects.ts:133`). Fallbacks: "Could not add the account.", "Could not open account setup", "Account setup is no longer open", "Already signing in", "Account setup was closed", "This window signs in to another account.", "This account signs in with a password.", "Secure credential storage is unavailable on this device".

**Password handling.** Never show server text, the password or a token in an error or log. The current page never keeps the password in its state. In one process that boundary disappears: use Rune's `SecretInput` (`rune: crates/rune-edit/src/secret.rs`), move the value straight to the engine and wipe it.

### 13.2 Attachment preview

`R/attachment-preview/`, `M/mail/attachment-actions.ts`.

- 920 x 760, minimum 520 x 420, titled with the filename, size and position remembered. Each open makes a new window.
- Strip: background color, gap 8. Filename 12 w500, or "Attachment preview"; size 10px muted, decimal units with one decimal. "Download" with `DownloadIcon`; a spinner while saving. "Could not save attachment." replaces the size in destructive 10px (`attachment-preview-app.tsx:119-133`).
- Loading: spinner and "Opening the envelope…", 14 muted, centered. Error: 32px `FileWarningIcon`, gap 12, padding 32: "Attachment preview is unavailable.", "Could not load attachment."
- **Image**: always full window width, height to match, scrolls. No zoom. "This image format could not be displayed."
- **PDF**: pages at full width, 24 apart, on black/20, white with a large shadow (`pdf-preview.tsx:137-200`). Pages render when within 900px of view, at display resolution, again on resize. "Preparing PDF…", "This PDF could not be displayed.", "Page {n} could not be displayed."
- Opening is refused with "This attachment cannot be previewed", "This attachment is not available yet", "This attachment is too large to open" (over 50 MB), "Could not find attachment" or "Could not open attachment preview" (`attachment-actions.ts:72-296`).
- Saving uses the native dialog, "Save attachment", writes the file readable only by the user, and marks it as downloaded so macOS checks it.

Rune: `PdfPreview::open(bytes: Arc<[u8]>)`, `page_count()` and `rasterize(&self, index: usize, max_edge_px: u32)` (`rune: crates/rune-image/src/pdf/mod.rs:138-173`). macOS only, blocking, at most 64 MiB in and 4096 px per edge. A 920pt wide portrait page at 2x is about 1840 x 2380, inside the limit; a very wide window on a 2x display can exceed it and would look softer. Run it off the UI thread.

### 13.3 Conversation window

`M/window/create-window.ts:142-212`, `R/routes/thread.$accountId.$threadId.tsx:19-30`, `R/routes/__root.tsx:37-46`.

- 760 x 720, minimum 520 x 420, title "Conversation — Kisa", bounds and maximized state remembered. One per account and thread; opening again focuses it.
- No sidebar. A fixed 42px background-colored strip over the scrolling conversation, whose top and bottom edges fade. Background color, room kept for the scrollbar.
- The normal conversation view without its close button. The close command is "Close window". Trashing, archiving and similar close it only once the server confirms.
- Replies, drafts and Undo work as in the main window. Undo belongs to the window that sent.

Rune: `Tx::open_shared_window(SharedWindowSpec)` shares state with the main window (`rune: crates/rune-host/src/window/spec/shared.rs:6-64`), so drafts and read state stay in step without messages between processes. Toasts, focus and hotkey scope must be kept per window.

## 14. Gaps, risks and proposed answers

| # | Gap | Severity | Proposal |
| --- | --- | --- | --- |
| 1 | Rune's HTML and plain-text output differ from what Kisa sends (3.4) | blocker | Kisa-owned serializer and parser, tested against the 14 fixtures |
| 2 | Rune stores one block per line; nested quotes and lists, several paragraphs per list item and list start numbers don't fit (3.5) | major | Flatten on load, tell the user, or extend `TextEdit`. Needs the user's choice, since existing drafts and templates could lose nesting |
| 3 | Signatures and forwarded originals are HTML | blocker | Reuse the reader's HTML renderer; do not build a second one |
| 4 | No macOS sheet for app windows in Rune: `begin_sheet_modal_for_window` is used only by file dialogs (`rune: crates/rune-shell/src/file_dialog/macos/live.rs:570`), and `transient_for` documents Wayland and X11 parents | major | Add a small AppKit sheet hook. Fallback: an in-window panel that slides from 42px down and blocks the main window |
| 5 | PDF preview is macOS-only | major | Use Rune's on macOS; pick a PDF library for Windows and Linux before promising those |
| 6 | Opening a stash loses unsaved composer text (5.3) | major | Stash the current text first. This departs from today's behavior, so confirm with the user |
| 7 | One process removes the renderer's isolation from passwords and hostile HTML | major | `SecretInput`, typed engine calls, no scripting in the HTML renderer, no remote loads without permission |
| 8 | date-fns patterns and system-locale dates have no direct Rust equivalent | major | ICU4X for localized dates; a port of the date-fns tokens with fixtures. Reject unknown tokens with "Unsupported date format" |
| 9 | Width-based layouts: titlebar at 512 and 576, breadcrumb 176 and 80, toolbar 624 and 364, template list 208 | minor | No container queries were found in Rune; compute from the measured width |
| 10 | The countdown digits use NumberFlow; Rune's `RollingText` uses another spring | minor | Use `RollingText`, compare recordings, tune |
| 11 | AI writing starts the user's Codex, Claude or OpenCode program | minor | Keep it. "No sidecar" concerns the mail engine; confirm that reading |
| 12 | A reply with no recipients enables Send and fails afterwards | minor | Keep for parity |
| 13 | No text preview exists, though the brief names one | minor | Leave out unless the user asks |
| 14 | A failed template leaves the typed `/query` deleted (12.3) | minor | Keep, or resolve before deleting; no visible change otherwise |

Not verified: rendered pixels against the running app; Rune's image formats beyond the crate list; drag and drop into an editor at an exact text position; Lucide icon coverage in Rune (bundle the SVGs).
