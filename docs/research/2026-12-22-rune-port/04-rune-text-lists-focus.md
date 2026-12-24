# 04. Rune cookbook: text, lists, keys, focus, overlays

Date: 2026-12-22. Rune rev `d6b9a6262ee1b30900a6e5128bb5462831204e89`.

Everything here was read from source. Nothing was compiled or run. Statements marked **[proto]** are deductions that need a small prototype before you build on them.

## 0. Path abbreviations and the ten decisions

| Prefix | Path |
| --- | --- |
| `RS/` | `/private/tmp/claude-501/s/128070062104/scratchpad/rune-src/crates/` |
| `EL/` | `RS/rune-el/src/el/` |
| `RE/` | `RS/rune-edit/src/` |
| `HL/` | `RS/rune-headless/src/` |
| `KIT/` | `RS/rune-kit-core/src/` |
| `KR/` | `apps/desktop/src/renderer/src/` in the Kisa repo |
| `TT/<name>` | `node_modules/.bun/@tiptap+extension-<name>@3.35.2+*/node_modules/@tiptap/extension-<name>/dist/index.js` in the main Kisa checkout (the worktree has no `node_modules`). `TT/extensions` is the package `@tiptap/extensions` |

Full signature indexes: `rune-src/docs/api-index.md` (El, Cx, Tx, App) and `rune-src/docs/kit-api-index.md` (headless and styled kit).

Decisions:

1. **Composer:** one `text_input` over a rich `TextEdit`. Do not fork Rune at the start. Write one Kisa module, `composer_html`, that owns HTML in and out (§2).
2. **Unrepresentable HTML:** keep the original string and send it unchanged until the user edits. The first edit flattens it (§2.3).
3. **Template variables and inline images** are both `Mark::Pill` with id prefixes `var:` and `cid:` (§1.6, §1.7).
4. **Markdown rules, autolink and the missing chords** are Kisa code in `on_input_change` and `on_input_key` (§1.4).
5. **Block spacing** uses `line_widget` with an empty element as a spacer **[proto]** (§1.3).
6. **Mail list:** `virtual_rows` + `scroll_anchor_off_top()`, with Kisa's own `on_key` and drag-paint state machine. `focus_group` is used only for its single Tab stop (§3, §5).
7. **Shortcuts:** Rune `Keymap` + `on_action_id`, rebuilt from Kisa's registry and overrides through `Tx::set_keymap`. Port Kisa's validation as pure Rust. Do not use Rune's recorder (§4).
8. **Overlays:** build Kisa's own thin popup, dialog and toast from El primitives. The styled kit's motion and layout differ (§6).
9. **Recipient field:** own component. The kit Combobox puts its search field inside the popover; Kisa types inline between chips (§6.4).
10. **Splitter:** own element with `HL/split_drag`; the kit `SplitPane` is ratio based (§8).

## 1. TextEdit and text_input

### 1.1 Model

`pub struct TextEdit { pub text: String, pub anchor: usize, pub focus: usize, pub focused: bool, pub affinity, .. }` at `RE/lib.rs:97-169`. It is one flat `String`; `\n` separates lines, marks are byte ranges, and each line has one block. Offsets are UTF-8 bytes. Drop wipes the text (`RE/lib.rs:246-252`). `Hash` covers the content and formatting (`RE/lib.rs:193-244`), so it can serve as a memo version.

```rust
// RE/model.rs:11-36, #[non_exhaustive]
enum Mark { Bold, Italic, Underline, Strike, Code, Link(String), Pill(String), Color(String) }
// RE/model.rs:105-133
pub struct MarkRange { pub start: usize, pub end: usize, pub mark: Mark }
pub struct ParagraphInfo { pub index: usize, pub range: Range<usize>, pub block: Block, pub soft_break: bool }
// RS/rune-text-types/src/block.rs:4-26
pub const MAX_LIST_LEVEL: u8 = 3;
enum Block { Paragraph, Bullet(u8), Numbered(u8), Quote, Code, Heading(u8), Rule }
```

| Need | API | Where |
| --- | --- | --- |
| Plain / rich | `TextEdit::new(text)`, `.rich()` | `RE/document.rs:13,114` |
| Build from parts | `from_parts(text, Vec<MarkRange>, Vec<Block>)`, `with_soft_breaks` | `RE/document.rs:92,344` |
| Read | `marks()`, `blocks()`, `soft_breaks()`, `paragraphs() -> Vec<ParagraphInfo>` | `RE/document.rs:303,308,328`; `RE/ime.rs:339` |
| Restrict | `allow_marks`, `allow_blocks`, `allow_color` | `RE/format.rs:23,62,45` |
| Selection | `range()`, `set_caret(byte)`, `set_selection(anchor, focus)`, `selected()` | `RE/lib.rs:729-764` |
| Insert | `insert(&str)`, `insert_pill(id, label)`, `replace_with_pill(range, id, label)`, `insert_rule()` | `RE/lib.rs:764`; `RE/pills.rs:23,38`; `RE/rules.rs:11` |
| Marks | `toggle_mark`, `set_mark`, `remove_mark`, `has_mark`, `active_marks`, `active_link() -> Option<&str>`, `set_link(Option<&str>)` | `RE/marks.rs:496,523,547,391,282,432,581` |
| Blocks | `active_block()`, `set_block`, `toggle_block`, `indent_list()`, `outdent_list()` | `RE/marks/block.rs:20,65,94,138,144` |
| Replace all | `replace_text` (drops history), `replace_text_recorded`, `amend_text` | `RE/document.rs:366`; `RE/amend.rs:522,245` |

### 1.2 The element

`pub fn text_input(edit: &TextEdit, style: TextStyle) -> El` (`EL/input.rs:101`).

```rust
text_input(&s.body, body_style)                       // text-sm (14), leading-relaxed (1.625)
    .key("composer-body")
    .on_edit(|s: &mut App| &mut s.body)               // EL/text/selection/field.rs:162
    .placeholder("Write a message", c.muted_foreground) // field.rs:74
    .caret(c.foreground, c.selection)                 // field.rs:96
    .return_inserts_newline(true)                     // EL/input.rs:235
    .spellcheck(true)                                 // field.rs:12
    .rich_style(rich)                                 // EL/text/spans.rs:699
    .on_input_change(after_edit)                      // EL/input.rs:311
    .on_input_key(before_key)                         // EL/input.rs:395
    .on_input_paste(paste)                            // EL/input.rs:351
    .on_input_copy(copy)                              // EL/input.rs:374
    .on_input_press(press)                            // EL/text/pills.rs:100
```

Kisa's counterpart: content class `flex-1 px-4 py-2 text-sm leading-relaxed`, extensions at `KR/components/mail/email-composer.tsx:264-287`, the scroller at `:358-362`.

**Single line.** `.single_line()` (`EL/text/wrap.rs:485`); Return then runs `on_submit(Fn(&mut S, &mut Tx))` (`field.rs:188`). Pasted newlines are flattened and marks are kept (`RE/input/paste.rs:118-140`). Use it for the template Subject field (`KR/templates/template-subject-editor.tsx`), where Enter submits and a newline becomes a space.

**Multi-line.** By default Return in a paragraph _submits_ and Shift+Return adds a line (`RE/input.rs:588`). A message body needs `return_inserts_newline(true)`: Return adds a line, and primary+Return reports a submit (`RE/input.rs:603-608`). Bind Mod+Enter in the keymap instead (§4), which runs first, and set no `on_submit`.

**Limits.** `max_len(n)` (`EL/input.rs:191`) counts Unicode scalars; `input_budget(InputBudget)` (`:203`) can count UTF-16. A field with a budget takes plain text only on paste (`RE/input/paste.rs:85`). The Subject limit counts the _source_ text including `{{ }}`, so do not use `max_len` there; check the length in `on_input_change` and undo or reject.

**Secure input.** `.secure()` on the element (`EL/input.rs:554`) or a `SecretInput` state (`RE/secret.rs:131-413`: `single_line()`, `toggle_visibility()`, `take_secret()`, `clear_and_hide()`, `expose_secret(|&str| ..)`). Use `SecretInput` for the app password: `take_secret()` moves the value out once, which matches Kisa's write-only rule. A secure field never spellchecks (`field.rs:5-11`), and IME composition is cancelled in it (`RE/input.rs:503`).

**IME.** Handled by the editor. Keys used by a composition never reach the keymap or `on_key_capture` (`RS/rune/README.md:308-311`). In your own `on_input_key` and `on_input_change`, return early when `edit.is_composing()` (`RE/ime.rs:385`), as Kisa does at `KR/components/mail/email-address-input.tsx:150`.

**Spellcheck.** `.spellcheck(true)`, off by default; on macOS it uses `NSSpellChecker`, marks words the caret has left, and adds suggestions and Learn Spelling to the field menu (`field.rs:6-11`). Pills are skipped; pass code ranges to `spellcheck_skip` (`:39`). Kisa never sets `spellcheck` in main, so Chromium's default applies to the body, and it turns checking off for the account name and account-setup fields (`KR/components/settings/settings-account-name-row.tsx:185`, `KR/account-setup/account-setup-app.tsx:199,215,291,683`). Its context menu has no suggestions (`apps/desktop/src/main/window/native-context-menu.ts:13-26`). Decision: spellcheck on for message, template and signature bodies and subjects, off elsewhere. The suggestions are a harmless addition.

**Context menu.** Match `native-context-menu.ts:13-26`: Undo, Redo | Cut, Copy, Paste, Paste and Match Style, Delete | Select All. Adjust the built-in one with `field_menu(build, on_pick)` (`EL/text/pills.rs:263`).

**Undo.** `undo()` and `redo()` at `RE/history/edit.rs:443,455`; ⌘Z and ⇧⌘Z are built in (`RE/input.rs:250-272`). Toolbar state comes from `history_len() -> (usize, usize)` (undo, redo) at `RE/history/edit.rs:473`. Group changes with `undo_group(|e| ..)` (`:416`) and split them with `break_history_group()` (`:54`). It keeps 128 steps and 1 MiB (`RE/history.rs:19-20`); tiptap keeps 100 steps and groups within 500 ms (`TT/extensions:674-675`). Loading another draft must not carry history across (`KR/editor/reset-history.ts:4`): replace the whole `TextEdit`. tiptap also binds Mod+Y to redo (`TT/extensions:695`).

### 1.3 Look of rich text

| Kisa CSS (`KR/assets/main.css`) | Rune | Status |
| --- | --- | --- |
| Lists `padding-left: 1.5rem` = 24 pt (`:253-261`) | Fixed: `round(14 * 1.45)` = 20 pt per level (`RS/rune-text-types/src/block.rs:119-131`) | 4 pt off; no setter |
| `p + p` margin 12 pt (`:263`) | No paragraph-spacing API on `text_input`; only code has a margin | Spacer, below |
| Quote bar 2 pt + 12 pt padding, muted text (`:267-271`) | Indent `round(14 * 1.1)` = 15 pt; `RichStyle.quote_bar` | Colour the text with `decorations`; 1 pt off |
| Link: primary, underline offset 0.15em (`:273-278`) | `RichStyle.link` | Offset not settable |
| Inline code: radius 4, padding 0.1em 0.3em (`:280-285`) | `RichStyle.code_bg`; the default span radius is 4 (`RS/rune-text-types/src/span/decoration.rs:14`) | No side padding. `span_boxes` has padding but is **ignored on `text_input`** (`EL/text/spans.rs:260,285`) |
| Code block: radius 6, margin 12, padding 12, scrolls sideways (`:287-293`) | `code_padding(12.0, 12.0)`, `code_spacing(12.0)` (`EL/text/spans.rs:736,741`) | Rune **wraps** long code lines; radius not settable that I found |
| Rule: 1 pt, margin 12 (`:301-305`) | `Block::Rule` | Margin by spacer |
| Empty-first-paragraph placeholder (`:245-251`) | `.placeholder` | Same |

**Spacer for `p + p` [proto].** `line_widget(self, at: usize, height: f32, child: El) -> Self` (`EL/pills.rs:369`) reserves height below the line holding byte `at`, and moves later lines, carets, selection and hit testing with it. For each pair of adjacent `Block::Paragraph` lines where the second has `soft_break == false`, add `.line_widget(end_of_first, 12.0, el())`. Do the same around rules. It is display only: nothing enters `text` or the HTML. Presses in the gap go to the spacer and do **not** move the caret (`EL/pills.rs:340-352`), so give it an `on_press` that focuses the field and sets the caret to the end of the line above. Check that a draft with many paragraphs stays fast.

If the spacer fails, the smallest fork is a `block_gap` in the paragraph layout next to the existing code margin (`RS/rune-text/src/paragraphs/layout.rs:465`) plus a list indent override in `Block::indent_pt`. Side padding for code chips would be a third small change: let `span_boxes` apply to inputs.

### 1.4 What the editor does not do, and Kisa must add

Built-in formatting chords are only ⌘B, ⌘I and ⌘U (`RE/format.rs:89-101`). There are no Markdown rules and no autolink anywhere in `RE/input.rs`.

**Chords.** Bind in the keymap with the context `editor` (§4). These are tiptap's defaults, which Kisa inherits:

| Keys | Action | Rune call |
| --- | --- | --- |
| Mod+E | Inline code | `toggle_mark(Mark::Code)` |
| Mod+Shift+S | Strikethrough | `toggle_mark(Mark::Strike)` |
| Mod+Shift+7 / 8 | Numbered / bulleted | `toggle_block(Block::Numbered(0))` / `Bullet(0)` |
| Mod+Shift+B | Quote | `toggle_block(Block::Quote)` |
| Mod+Alt+C | Code block | `toggle_block(Block::Code)` |
| Mod+Alt+0 | Paragraph | `set_block(Block::Paragraph)` |
| Shift+Enter | Line break | built in for rich fields (`RE/input.rs:562-568`) |
| Mod+Enter | Line break in tiptap, but Kisa's send command | Send; swallow it if sending is off (`KR/editor/composer-hotkey-guard.ts:28-60`) |
| Mod+Y | Redo | `redo()` |

**Input rules.** In `on_input_change`, when the change was typed (check `Tx::input_cause()`, `EL/tx/keys.rs:191`) and the caret is not in code, test the text from the line start to the caret:

| Typed | Result |
| --- | --- |
| `- `, `+ ` or `* ` at line start | Bullet |
| `1. ` (any number) | Numbered; Rune cannot store a start other than 1 |
| `> ` | Quote |
| ` ``` ` or `~~~` then space or Enter | Code block (the language is dropped) |
| `---`, `—-`, `___ `, `*** ` (the last two need the space) | Rule (`TT/horizontal-rule:62`) |
| `**x**`, `__x__`, `*x*`, `_x_`, `~~x~~`, `` `x` `` | Bold, bold, italic, italic, strike, code |
| `{{expr}}` | Variable pill, only where `enableTemplateVariables` is set (`KR/templates/template-variable.ts:11-13`) |
| A URL followed by a space or Enter | Link (autolink, `TT/link:52-105,362`) |

Do each conversion in its own `undo_group`, so the first undo restores the literal characters. The mark rules also run on pasted text in tiptap; apply the same function to the pasted range.

**Leaving a mark.** Typed text at the end of a mark inherits it, links included (`RE/marks.rs:162-176`). tiptap's Link is inclusive when autolink is on (`TT/link:353`), so this agrees.

**Code block exit.** Return on an empty code line leaves the block (`RE/input.rs:575-583`). tiptap needs three Enters. Accept the difference or handle Return in `on_input_key`.

**Escape.** The editor blurs on Escape (`RE/input.rs:340-344`). In Kisa Escape closes the composer or slash menu. A keymap binding for Escape runs earlier and wins.

**Tab.** It indents a list item, inserts a tab in code, and otherwise moves focus (`RE/input.rs:326-338`), as in Kisa.

### 1.5 Links

- Open the link popover from `active_link()`, and prefill its URL.
- `set_link(Some(url))` or `set_link(None)` acts on the selection. Kisa first extends an empty selection to the whole link (`extendMarkRange` in `KR/components/mail/email-composer-link-button.tsx`). In Rune, find the covering range yourself: the `MarkRange` in `marks()` with `Mark::Link(_)` and `start <= caret <= end`, then `set_selection`.
- Keep `normalizeLinkHref` (`email-composer-link-button.tsx:24-28`) and its errors "Enter a link" and "Enter a valid link".
- **Allowed schemes differ.** Rune's `is_safe_href` keeps `http`, `https`, `mailto`, `tel` and scheme-less links (`RE/html.rs:38-59`). tiptap also keeps `ftp`, `ftps`, `callto`, `sms`, `cid` and `xmpp` (`TT/link:309-326`). The narrower set is fine for new links, but it silently unlinks those in imported drafts. §2.3 covers unedited ones.
- Clicking a link must not open it (`openOnClick: false`, `email-composer.tsx:268-270`). Set no `on_link` handler.

### 1.6 Template variables

`Mark::Pill("var:" + expression)` with the label `{{expression}}`. A pill is atomic: the caret steps over it and Backspace removes it whole.

Style, from `main.css:332-338`:

```rust
PillStyle::new().bg(c.muted).fg(c.muted_foreground).radius(5.6).pad_x(4.8).margin_x(0.0)
// builder: RS/rune-el/src/el.rs:269-345; attach with El::pill_style, EL/text/pills.rs:196
```

The vertical padding (0.8 pt) cannot be set. `pill_copy_text(|id| ..)` (`EL/input.rs:392`) must return `{{expression}}`, so a plain-text copy pastes back as a variable. In a Code line a pill becomes plain text (`RE/pills.rs:70`), which still sends the right token. To convert loaded or pasted text, scan with Kisa's paste pattern and call `replace_with_pill` from the last match to the first.

### 1.7 Inline images

`Mark::Pill("cid:" + id)` with the label `[Image: name]`, plus:

```rust
.pill_inline_image(move |id| previews.get(id).map(|p| InlineImage::new(p.pixels.clone(), w, ascent, descent)))
// EL/pills.rs:224; InlineImage::new(pixels, width, ascent, descent) EL/pills.rs:510
```

You compute the size: natural size, scaled down to the field's content width and 384 pt high (`max-height: 24rem`, `main.css:307-316`). Add 6 pt to ascent and descent for the margins.

Missing features and answers:

- **Corner radius 6:** `InlineImage` has none. Round the pixels when decoding, at device scale.
- **Selected ring** (2 pt, offset 2): not available. Draw it as an overlay from `Cx::field_selection_bounds(&self, key: &str) -> Option<[f32; 4]>` (`RS/rune-el/src/runtime/selection_rects.rs:246`) while the selection is exactly one image pill **[proto]**.
- **Selecting by click:** `on_pill_press<S>(Fn(&mut S, &str, PointerPress, &mut Tx) -> bool)` (`EL/text/pills.rs:224`); set the selection over the pill and return `true`.
- **Preview not loaded or missing:** return `None` and the pill shows its label as a chip. Kisa shows a 128 x 40 pt box (`main.css:323-330`); use a rendered placeholder image for an exact match.
- **Drop at a point:** `on_drop_files` (`EL/drop.rs:476`), then `Tx::drop_point()` (`EL/drop.rs:695`) and `Tx::text_offset_at(key, x, y, |s, Option<usize>, tx| ..)` (api-index:1736) give the byte offset.
- **Pasted files:** `on_input_paste` with `ClipboardContent`; return `true` when you take them. Keep the limits of 2 MiB each and 8 MiB in total (`docs/architecture/mail-drafts.md:37`).
- **Failure and discard:** keep `insertComposerFiles` semantics (`email-composer.tsx:93-142`): drop the attachment if the draft changed while the file was read.

### 1.8 Paste and copy

A rich field pastes sanitised HTML by itself: the runtime calls `paste_html` when `edit.is_rich()` (`RS/rune-runtime/src/runtime/input/keys.rs:470-480`). The doc comment at `EL/input.rs:340` that a field "pastes plain text only" is true for plain fields.

Kisa should take the paste over anyway, to map variable spans, images, autolinks and Markdown:

```rust
.on_input_paste(|s: &mut App, clip: &ClipboardContent, tx: &mut Tx| -> bool {
    let Some(html) = clip.html() else { return false };
    let html = composer_html::prepare_import(html);        // §2.2
    s.body.paste_html_with(&html, clip.text(), options()); // RE/input/paste.rs:52
    true
})
```

Rules the editor already applies: in a Code line only plain text is pasted (`RE/input/paste.rs:95-100`); in a single-line field lines are joined (`:118-140`). Pasting a URL over a selection must link the selection (`linkOnPaste`, `TT/link:300,360`): test the plain text first and call `set_link`. For _Paste and Match Style_ call `paste(&str)` (`:6`).

For copy, return `ClipboardContent::new(plain).with_html(..)` from `on_input_copy` with `composer_html::serialize` applied to the selection. Otherwise Rune writes `data-pill` spans that the Electron app and other mail clients do not know.

### 1.9 Autocomplete at the caret (template slash menu)

Kisa's rules: trigger `/` followed by `[^\s/]*`, only in a paragraph, at its start or after a space, line break or atom, at most 8 results, empty text "No template answers to that name.", label "Templates" (`KR/templates/template-slash-command.tsx:16-49`). Escape remembers the start of the dismissed match, so the menu stays closed until a new `/` (`KR/editor/use-tiptap-trigger-menu.ts:26-120`).

```rust
// view
if let Some(m) = &s.slash {                                     // recomputed in on_input_change / on_input_selection
    if let Some(caret) = cx.caret("composer-body") {            // RS/rune-el/src/runtime/cx.rs:775
        layer.push(popup_list(..)
            .anchored_rect_fit(caret, Side::Bottom, Align::Start, 4.0) // EL/anchor.rs:176
            .key_layer(|s: &mut App, ev, tx| slash_key(s, ev, tx)));   // EL/focus/modal.rs:152
    }
}
```

- `key_layer` gets keys before the editor while the field keeps focus (`EL/focus/modal.rs:141-152`), and before the keymap (`RS/rune-host/src/app/keymap.rs:5-19`). Handle Up, Down, Enter, Tab and Escape; return `false` for the rest.
- `Cx::caret` is the caret as last drawn, so the popup lands one frame after each edit (`cx.rs:771-774`). Kisa anchors to the caret too. To stop it moving while typing, anchor to the caret position saved when the match started.
- Give the field `active_descendant(option_key)` and `controls(list_key)`, and announce the result count (Kisa has an `sr-only` status).
- On choice: `undo_group(|e| { e.set_selection(start, caret); e.insert(""); .. })`, then apply the template (`email-composer.tsx:369-390`).
- Popup look: `KR/components/ui/trigger-menu.tsx` (gap 4, max height 160, min width 224), motion in §6.1.

The kit's `PopupList` (`KIT/overlays/popup_list.rs:361`) was made for this and accepts `anchor_rect`; use it if its rows can take Kisa's exact style. Its opening motion differs (§6.1).

## 2. Composer HTML: where TextEdit cannot represent tiptap output

`body.html` goes into the sent message, drafts, templates and signatures. `body.text` decides emptiness (`KR/mail/mail-draft.ts:44-45`), feeds the plain-text part and is what template validation reads (`apps/desktop/src/main/templates/composer-templates.ts:79`). Both must keep their shape, because both apps may read the same stored rows.

### 2.1 Differences

| # | tiptap | TextEdit | Loss |
| --- | --- | --- | --- |
| 1 | `<li><p>x</p></li>`, `<blockquote><p>x</p></blockquote>` | `<li>x</li>`, `<blockquote>x</blockquote>` (`RE/html/serialize.rs:113-135,199-224`) | Shape only |
| 2 | `<a target="_blank" rel="noopener noreferrer nofollow" href>` (`TT/link:365-368`) | `<a href>` (`RE/html/serialize.rs:365-377`) | Shape only |
| 3 | Two paragraphs in one `<li>` | The second becomes a new item (`RE/html/parse.rs:405`) | **Structure** |
| 4 | List, code block or rule inside a quote | One block per line; the quote is lost (`RE/html/parse.rs:123-137`) | **Structure** |
| 5 | Nested quotes | One level | **Structure** |
| 6 | Any list depth | 4 levels (`block.rs:4`) | Rare |
| 7 | `<ol start="3">` | Starts at 1 | **Numbers** |
| 8 | `<pre><code class="language-x">` | Language lost | Invisible in Kisa |
| 9 | `<span class="template-variable" data-template-variable="e">` | Only `<span data-pill>` is read or written (`RE/html/parse.rs`; `serialize.rs:288-355`) | Mapped |
| 10 | `<img alt="name" src="cid:ID">` | `from_html_with_images` / `to_html_with_images` (`RE/document.rs:163,210`) | Mapped |
| 11 | `getText()` joins blocks with a blank line | One `\n` per line | Mapped |
| 12 | `<p></p>` for an empty document | Differs | Mapped |
| 13 | Links to `ftp`, `sms`, `xmpp` and so on | Unlinked | §1.5 |

Not an issue: headings are disabled in Kisa (`email-composer.tsx:267`), so also call `allow_blocks` without headings, and never call `allow_color`. Imported headings then become paragraphs, as with tiptap.

Rows 4 and 5 are reachable from the UI: in tiptap, pressing Quote inside a list wraps the list. In Rune it turns the item into a quote.

### 2.2 `composer_html` (required)

```rust
pub fn parse(html: &str) -> Parsed;                 // Parsed { edit: TextEdit, lossless: bool }
pub fn serialize(edit: &TextEdit) -> ComposerValue; // ComposerValue { html, text, is_empty }
```

`parse`:

1. Run a small HTML tree pass (use the parser chosen for message HTML; do not use regular expressions).
2. Rewrite variable spans to `<span data-pill="var:e">{{e}}</span>`, and unwrap a single `<p>` in `li` and `blockquote`.
3. Call `TextEdit::from_html_with(html, HtmlOptions::new().keep_pills(true).import_images(f))` (`RE/document.rs:173`; `RE/html/options.rs:173-238`). `f` returns `HtmlPill::new("cid:ID", label)` for `cid:` sources and `None` for all others: remote images must not get into a draft.
4. Set `lossless = normalize(serialize(edit).html) == normalize(html)`.

`serialize` walks `paragraphs()` and `marks()` itself instead of patching `to_html()`:

- Consecutive `Bullet` or `Numbered` lines become nested `ul`/`ol` with `<li><p>..</p></li>`; consecutive `Quote` lines one `<blockquote>` of `<p>`; consecutive `Code` lines one `<pre><code>` joined by `\n`; `Rule` becomes `<hr>`.
- A line with `soft_break == true` joins the previous one with `<br>`.
- Marks: `strong`, `em`, `u`, `s`, `code`, and `a` with the attributes of row 2. Check tiptap's mark nesting order against real output before fixing it.
- Text: blocks joined with `\n\n`, soft breaks as `\n`, images as `[Image: name]` (`KR/components/mail/composer-inline-images.ts:142`), variables as `{{expr}}` (`template-variable.ts:133-135`). Nested blocks and list items need golden files; tiptap's separator between them was not verified.

Tests, all required because this decides what is sent: golden HTML and text pairs generated by the current tiptap editor, `serialize(parse(x)) == x` for every representable input, and `lossless == false` for rows 3 to 8.

### 2.3 Content that does not fit

**Smallest solution: keep the source until the first edit.**

```rust
struct ComposerDoc { edit: TextEdit, source: Option<ComposerValue>, lossless: bool }
```

`source` is what was loaded. `value()` returns `source` while it is `Some`, and `serialize(&edit)` afterwards. `on_input_change` sets it to `None`. Opening, sending or saving an untouched draft, template or signature is then byte-identical. Editing flattens rows 3 to 7.

This can visibly change a structured template or signature on its first edit. If that is not acceptable, the next step is a Rune fork with a quote depth on every line (`Block` plus `quote: u8`), covering rows 4 and 5. It touches the model, HTML code, layout indent and painting. Do not start there.

Generated content does not have this problem: the quoted original of a reply is not in the editor, and signatures are kept outside the body as a frozen snapshot (`mail-drafts.md:35`).

## 3. Virtual lists

### 3.1 Recipe

```rust
col().key("mail-scroller").scroll(ScrollSpec { stick_bottom: false }).child(
    col().key("mail-rows")
        .role("grid").multiselectable(true).row_count(n).label("Conversations")
        .growth(GrowthSpec::default())                       // required; EL/growth.rs:16
        .virtual_rows(n, 88.0,                               // EL/virtual_rows/builders.rs:103
            |s: &App, i| Cow::Borrowed(s.rows[i].key.as_str()),   // "{account}:{thread}"
            |s: &App, i| memo(&s.rows[i].key, s.rows[i].revision, || mail_row(s, i)))
        .scroll_anchor_off_top()                             // EL/scroll.rs:223
        .virtual_selected_row(s.current.as_deref())          // EL/focus.rs:466
        .on_visible_rows(|s: &mut App, r: Range<usize>| s.wants_page(r.end)))  // builders.rs:601
```

Exact signature: `virtual_rows<S: 'static>(self, count: usize, estimated_row_height: f32, key: impl for<'a> Fn(&'a S, usize) -> Cow<'a, str> + 'static, build: impl Fn(&S, usize) -> El + 'static) -> Self`.

Rules: the element needs `growth`, must sit inside a scroll element, and can hold no other children. Rows are matched by key, never by index. Put the empty state, the trailing note and the 16 or 80 pt bottom clearance beside it in the scroller.

| Need | Rune | Kisa |
| --- | --- | --- |
| Variable height | Automatic; the estimate only covers unmounted rows | Estimate 88, `KR/components/mail/thread-list.tsx:787` |
| Known heights | `virtual_row_heights` + `virtual_row_heights_version` (`builders.rs:418,434`) | Optional: day headings make a row taller |
| Overscan | `virtual_overscan(overscan, edge)` in _viewports_, default 2.0 and 1.75 (`:300`) | 8 rows, `KR/primitives/mail-list.ts:90` |
| Keep the position on insert | `scroll_anchor_off_top()`: only when scrolled past 0.5 pt | Same rule, `mail-list.ts:503-516,614-643` |
| Scroll to a row | `Tx::scroll_center_in(scope, key)`, `.._instant`, `scroll_into_view_in` (`EL/tx/scroll.rs:280,284,268`). They work for unmounted rows | Center and glide, or jump when the last move was under 150 ms ago (`KR/mail/thread-selection.ts:12-31`) |
| Paging | `on_visible_rows`: use `range.end + 8`; it reports visible rows, not overscan | `shouldLoadNextPage`, `thread-list.tsx:724-744` |
| Reset on mailbox change | `Tx::scroll_to_instant` to 0, or a new `key` | `thread-list.tsx:715-722` |
| Save and restore a position | `Tx::read_anchor(list_key, ..)` (`EL/tx/pick.rs:551`), `scroll_to_anchor` | n/a |

The scroll glide uses Rune's own spring; Kisa uses the browser's `scrollTo({behavior: "smooth"})`. If they feel different, `scroll_to_with` takes a spring (`EL/tx/scroll.rs:393`).

### 3.2 Pinned day heading

`virtual_sticky_headers(indices)` (`builders.rs:556`) needs headers to be rows of their own. Kisa keeps the heading _inside_ the first row of the day and draws a second, pinned one that takes no room (`KR/primitives/mail-list-root.tsx:35-134`). Separate header rows would change row counts, keys and row animations. Keep Kisa's design: an absolutely placed heading over the scroller whose day comes from the first index in `on_visible_rows`.

### 3.3 Row motion

`GrowthSpec { spring: Spring, edge: StreamEdge }` (`RS/rune-el/src/el.rs:194`) eases row heights and slides reordered rows from where they were drawn, which is what Kisa's `AnimatePresence` plus `layout="position"` do. Two points to check against the motion spec:

- Its curve is a spring; match Kisa's durations there.
- Transitions play only in commits caused by input; changes from a sync apply at once unless the handler calls `Tx::animated` (comment above `EL/motion.rs:461`). Kisa animates sync changes too, so the mail store's update handler must call it.

Rows that scroll into view do not replay their entrance (same comment), matching `initial={false}`.

## 4. Keys and shortcuts

### 4.1 Order

From `RS/rune/README.md:303-345`: 1 IME, 2 `App::on_key_capture`, 3 `key_layer`, 4 `on_key_preview`, 5 `on_key` (skipped in text fields), 6 default button, 7 `on_input_key` then `on_escape`, 8 unfocused `App::on_key`, 9 built-in focus navigation, 10 the text editor, 11 focused `App::on_key`, 12 copy of selected text, 13 paging.

Keymap bindings run after steps 1 to 4 and **before** `on_key`, `on_input_key` and the editor (`RS/rune-host/src/app/keymap.rs:5-19`).

**This is the reverse of Kisa**, where a shortcut runs _after_ the focused element's handlers and skips a key they used (`docs/architecture/hotkeys.md:66`). So in Rune every command that a control may claim needs a guard. A handler that returns `false` declines and the key continues.

### 4.2 Mapping

```rust
App::keymap(self, keymap: Keymap) -> Self                              // RS/rune-host/src/app/keymap.rs:15
Tx::set_keymap(&mut self, keymap: Keymap)                              // EL/tx/keymap.rs:63
El::key_context(self, tag: impl Into<String>) -> Self                  // EL/handlers/keymap.rs:159
El::key_context_kv(self, key: impl Into<String>, value: impl Into<String>) -> Self  // :170
El::on_action_id<S>(self, id: impl Into<String>, f: impl Fn(&mut S, &mut Tx) -> bool + 'static) -> Self // :223
```

| Kisa (`KR/hotkeys`) | Rust port |
| --- | --- |
| `commands.ts` registry, 121 commands | A static table: id, defaults, Mac defaults, `input`, `repeat`, `scope`, label |
| Overrides, storage key `kisa.shortcuts.v1` | Parsed as at `keymap.ts:140-182`; every change builds a new `Keymap` and calls `Tx::set_keymap` |
| Active layer (`layer-model.ts:23-94`) | Compute the top layer in state; `key_context_kv("layer", ..)` on the root; bind with `when` |
| `input: "ignore"` | `when "!text"`; put `key_context("text")` on each field's wrapper |
| Bare letter in an `input: "allow"` command | Bind only if `worksInText` (`bindings.ts:139-150`), otherwise add `!text` |
| Control keeps its plain keys (`focused-control.ts:97-153`) | Port the function; use context tags such as `keeps_enter` and `keeps_vertical` on controls |
| `repeat: once / ignore-key-repeat` | In the handler: `if tx.key_repeat() { return true; }` (`EL/tx/keys.rs:48`) |
| `enabled: false` | Return `false` |
| `target`, `layer` options (`use-app-command.ts:34-138`) | Put `on_action_id` on that element instead of the root |
| A modal pauses commands | Built in: the modal boundary blocks bubbling (`RS/rune-runtime/src/runtime/input/keymap.rs:423-520`) |
| `HotkeyHint`, title `Text (keys)` | Kisa's own formatter over the same table; `Cx::shortcut_label(id)` (`RS/rune-el/src/runtime/cx/keymap.rs:74`) formats differently |
| Hints after holding Mod for 400 ms (`use-hotkey-hints-revealed.ts:14,44-109`) | `App::modifier_keys()` (`RS/rune-host/src/app/options.rs:208`) + `on_key_capture` + a timer |

Binding API: `Keymap::bind_when(seq, when, action)` (`RS/rune-el/src/input/keymap.rs:220`), `KeyBindings::parse_alternatives("mod+k, mod+shift+p")`, predicates with `||`, `&&`, `!` and parentheses. Parse Kisa's `Mod+Shift+K` strings through one tested converter.

Port `bindings.ts` and `keymap.ts` as pure Rust with their rules: at most 4 bindings (`keymap.ts:20`), reserved keys (`bindings.ts:152-204`), shifted symbols (`:73-116`), conflicts only between layers that can coexist (`keymap.ts:36-41,73-92`) and Reassign (`:102-127`). Rune's `detect_conflicts` does not know Kisa's layers.

**Recorder.** Do not use `ShortcutRecorder` (`HL/shortcut.rs:628`): it treats Backspace as "clear" (`:17-21`), but Kisa records Backspace, which is in the Mac default for Trash. Build it from a focusable element with `on_key_preview`; leave Tab and Escape unhandled. Suspend the global keymap while recording with a context (`recording`) that every binding excludes.

**F6.** Rune cycles landmarks on F6 (`RS/rune-runtime/src/runtime/input/focus/mod.rs`, `LANDMARK_ROLES`). In Kisa it moves to the toasts. A keymap binding wins because it runs before step 9.

## 5. Focus and roving focus

Call `cx.web_focus()` (`RS/rune-el/src/runtime/cx.rs:496`) on every view run: buttons, links, tabs, switches and comboboxes become Tab stops and take focus on click, as in Kisa.

| Need | API |
| --- | --- |
| Move focus | `Tx::focus(key, ring: bool)`, `focus_in(scope, key, ring)`, `focus_when_shown` (`EL/tx/focus.rs:54,61,89`) |
| Read | `Tx::focused()`, `focus_within(key)`, `text_focused()` (`EL/tx/keys.rs:236,294,272`) |
| Roving group | `focus_group()` (`EL/focus.rs:400`) + `focus_group_axis`, `_wrap`, `_memory`, `_active(key)`, `_item(bool)` (`EL/focus/group.rs:60-113`) |
| Selection follows focus | `focus_follows()` (`EL/focus.rs:476`) |
| Keep focus on press | `preserve_focus_on_press(true)` (`EL/focus.rs:471`) |
| Return focus | `focus_return(trigger)` (`EL/focus.rs:659`) |
| Initial focus in a modal | `autofocus()` (`EL/focus.rs:681`) |
| Ring | `focus_ring(width, offset, color)` (`EL/focus/ring.rs:13`) |

Defaults: `menu`, `listbox`, `list` and `tree` move on Up and Down only; `list`, `tree` and `grid` stop at the ends; the others wrap (`EL/focus.rs:386-399`). Type-to-select applies to `menu`, `listbox`, `list`, `tree` and `tablist` but not `grid`, so the mail list's letter shortcuts are safe.

Use `focus_group` for tabs, toolbars, menus and the sidebar. Kisa's ToggleGroup moves focus with arrows and selects on press: call `no_focus_follows()` (`EL/focus.rs:501`), because radio and tab items press themselves otherwise.

**Mail list.** Kisa's movement is not a plain group: it starts from the visible midpoint, centers, and goes into row buttons with Left and Right (`mail-list.ts:305-385`). Therefore **[proto]**:

- `focus_group().focus_group_active(current_key)` on the grid gives the single Tab stop.
- `on_key` on the scroller handles the arrows and Enter at step 5, before the group's own navigation at step 9. Ignore them with Alt, Ctrl or Command (`mail-list.ts:687-709`).
- Row buttons get `focus_group_item(false)` and `focusable(true)` only in the current row; otherwise each is an extra Tab stop.
- After a removal, compute the next row (`KR/mail/thread-selection.ts:90-112`) and call `Tx::focus` in the same handler that starts the exit.
- A focused row scrolled out of the window: Kisa keeps it mounted (`mail-list.ts:185-189`). Rune documents this for a focused field and has `virtual_keep_mounted_up_to` (`builders.rs:337`); check that arrows still work from an unmounted current row.

## 6. Overlays

### 6.1 One popup recipe

All Kisa popups except menus and selects use opacity and scale 0.95 over 100 ms, entering and leaving. `transition_motion` accepts a timed curve, so it can be exact:

```rust
let ease = Curve::tween(0.1, Easing::cubic(0.4, 0.0, 0.2, 1.0)); // Tailwind's default curve; confirm in the motion spec
el().transition(Transition::scale(0.95))                         // RS/rune-motion/src/transition.rs:260, fades too
    .transition_motion(ease, ease)                               // EL/motion.rs:482
```

Set the transform origin to the anchored side, as `origin-(--transform-origin)` does.

The kit cannot do this: `KIT/overlays/popover.rs:28-45` opens without motion, fades out on a 0.25 s spring and has no scale. Use the kit's El-level pieces: `anchored`, `anchored_fit` (shrinks and flips), `anchored_flip` (`EL/anchor.rs:107,136,236`), `modal_tx(click_outside, dismiss)` (`EL/focus/modal.rs:76`) and `focus_return`.

| Overlay | Kisa values | Notes for Rune |
| --- | --- | --- |
| Menu, Select | List: radius 8, padding 4, ring 1 at 10% foreground, medium shadow; item: min height 28, radius 6, padding 8 x 4, icon 14, highlight 10% foreground (`KR/components/ui/popup-styles.ts:3-7`); gap 4, menu min width 128 | **No transition**: `Transition::none()`. `role("menu")` + `focus_group()` gives arrows, Home, End and type-to-select. For submenus, `HL/menu_aim.rs` has the pointer triangle |
| Popover | 288 wide, padding 10, gap 16, radius 8 (`popover.tsx:48`) | Must stay open when the window loses focus (`popover.tsx:22`); check Rune's popup default |
| Tooltip | Opens at once; dark, radius 6, padding 12 x 6, arrow; above, gap 4 (`tooltip.tsx:20-102`) | `El::help` + `help_above` + `help_keys` with one `Cx::help_look(HelpLook)`; it has delay, fade and `fade_scale` (`RS/rune-el/src/runtime/help_look.rs:13-45`). A press must close it with no exit; Escape must close it _and_ reach the app |
| Dialog | Backdrop black 80% + slight blur; radius 12, padding 16, max width 384 (`dialog.tsx:30,53`) | `modal_tx` on a full-window layer; `role("dialog")`, `labelled_by`, `described_by`. Destructive confirmation: `role("alertdialog")` with `autofocus()` on Cancel |
| Command picker | `KR/components/ui/command.tsx`: list max height 288 | No command palette exists in the kit. Search field + `role("listbox")` with `active_descendant`. The first Escape closes it (`command.tsx:35-55`) |
| Toast | Below | Below |

### 6.2 Toast

Kisa (`KR/components/ui/toast.tsx:33-43`): 356 wide, 24 from the bottom right; older ones peek 14 above and scale by 5% each; expanded spacing 14; 400 ms ease-out on position, scale, opacity and height; swipe to dismiss; countdown with a filling bar and a number.

Use the state machine `HL/toast.rs` (`ToastStack<O>`, `ToastEvent`, `ToastEffect`, `ToastTimer`, lines 59-213): it handles expand on hover, pausing, paging and timers. Draw the toasts yourself and do **not** use `place`: its gap and peek are constants of 12 pt, and it shows only 3 toasts (`HL/toast.rs:29-38`). Kisa uses 14 pt. Compute lift, scale and height from the index and measured heights with the CSS formulas above. Undo deadlines must keep Kisa's wall-clock rule (`endsAt`), since the send happens at that time, not when the bar ends.

### 6.3 Tabs

`role("tablist")` + `focus_group()`, children `role("tab")` with `selected` state and `controls(panel)`. Settings tabs are vertical: `focus_group_axis(FocusGroupAxis::Vertical)`. Or use `HL/tabs.rs` (`Tabs::new(key)`, `.axis`, `.selected`, `build_tablist()`, lines 262-454).

### 6.4 Recipient field with chips

Source: `KR/components/mail/email-address-input.tsx`. Build it as a wrapping `row` of chips and one single-line `text_input`, plus a popup anchored to it.

What to take from Rune: `HL/combobox/chips.rs` for chip keys (`handle_combobox_chip_key`, `handle_combobox_search_preview_key`, lines 255-341) and `handle_combobox_search_key_with` (`HL/combobox/mod.rs:430`) for Up, Down, Enter, Escape and Backspace on an empty query. Use `ComboboxFilter::External`; Kisa filters itself. Note that `ComboboxState` clears its search when toggled open (`mod.rs:128-131`), while Kisa keeps the draft when the list closes. If that gets in the way, use a plain `TextEdit` and your own highlight.

Rules to keep, in this order in `on_input_key`:

1. Composing: do nothing (`:150`).
2. Tab with a hint: add the hinted address (`:154-159`). Otherwise Tab leaves and blur commits.
3. A send command: add the hint or the typed address first; an invalid draft stops the send (`:161-186`). Since a keymap action runs _before_ `on_input_key`, do this inside the send action.
4. Enter: take the highlight unless the typed text is already a whole address it does not complete (`:57-66,188-193`).
5. `,`, `;` and space: commit (`:50,194-199`).

Blur commits too (`:298-301`). An invalid address stays with the error "Invalid email address" and a Clear button. The hint after the draft (arrow, address at 60%, `Tab` key) needs the input to shrink to its text: Kisa uses `field-sizing-content`. Size the field from measured text, or draw the hint at `Cx::caret` **[proto]**.

Chips: height 24, pill shape, padding 10 left and 6 right, max width 256, remove button 14 (`combobox.tsx:58,73`).

## 7. Selecting, dragging and reordering

### 7.1 Multi-selection in the mail list

Kisa has **no Shift+click range selection**. Selection is the checkbox, the select key, Mod+A (at most 5,000) and dragging over checkboxes. Do not add ranges. If wanted later, `Tx::mods().shift` (`EL/tx/keys.rs:148`) is available in `on_press`.

Drag-paint, from `KR/primitives/mail-list.ts:121-153,423-491`:

```rust
checkbox.preserve_focus_on_press(true)
    .on_drag(|s: &mut App, d: &mut Drag, tx: &mut Tx| {   // EL/handlers/press_drag.rs:223
        let [x, y] = d.window_point();                    // EL/handlers.rs:204
        match d.phase {
            Phase::Down => s.paint_start(row, tx),        // paints the pressed row at once
            Phase::Move => { s.paint_to(y, tx); if near_edge { tx.drag_repeat_next_frame() } }
            Phase::Up   => if d.cancelled() { s.paint_restore() } else { s.paint_commit(tx) },
        }
    })
```

- `on_drag` reports Down at once, so the pressed row is painted without waiting for travel. (`drag_threshold` concerns `drag_out` and `claims_drag_axis` only, `press_drag.rs:392-406`.)
- Up is also sent for a cancelled gesture, so check `cancelled()` (doc at `press_drag.rs:218-222`).
- Find the row under the pointer by clamping `x` into the list and calling `Tx::elements_at_in(list, x, y, ..)` (`EL/tx/pick.rs:251`); its answer arrives in a callback. Rows outside the viewport cannot be hit, so clamp `y` as well.
- Auto-scroll: edge 64, up to 18 pt per frame, overshoot 32 (`mail-list.ts:90-95`). `Tx::drag_repeat_next_frame()` (`EL/tx/press.rs:260`) repeats the handler while held. Kisa's speed is per frame: scale by frame time so 120 Hz screens do not scroll twice as fast.
- The drag owner may be virtualised away while scrolling. **[proto]** Safer: put `on_drag` on the scroller and start only if the press hit a checkbox.
- On commit announce `"{n} selected"` and focus the current row.

### 7.2 Reorder by drag and keyboard

`SortableList` (feature `sortable`) covers both uses: the account sidebar (`KR/components/shell/sidebar/sidebar-account-row.tsx:177`) and signature items (`KR/components/settings/signature-items-editor.tsx:200-310`).

```rust
SortableList::<App>::new("accounts").label("Accounts").gap(0.0)
    .items(accounts.map(|a| SortableItem::with_handle(&a.id, &a.label,      // KIT/sortable/items.rs:206
        move |h| row().child(h.bind(grip_button())).child(body))))
    .state(&s.sort, |s| &mut s.sort)                                        // KIT/sortable/list.rs:313
    .on_move(|s, mv| s.reorder(mv))                                         // :326
    .ghost_lock_x(true).build(&kit)                                         // :265,379
```

| Behaviour | Kisa | Kit |
| --- | --- | --- |
| Start and drop by key | Space or Enter on the handle | Same in `Standard` mode (`KIT/sortable/keyboard.rs:155-201`) |
| Move | Arrows, Home, End | Same, plus Page keys and Alt+arrows |
| Cancel | Escape | Escape; leaving the handle cancels too (`handlers.rs:448-461`) |
| Handle state | `aria-pressed` while moving (`KR/primitives/sortable-list.ts:58-61`) | Not found in the kit; set it on the handle from the sort state |
| Members change during a move | Cancel (`sortable-list.ts:31-42`) | Not verified; send `SortableEvent::Cancel` yourself |
| Dragged look | 60% opacity, vertical only | `SortableLiftStyle::Flat { opacity: 0.6 }` + `ghost_lock_x(true)` |

`ghost_lock_x` is documented for the ghost presentation; check that the lift presentation also stays on the vertical axis.

## 8. Splitter

`SplitPane` (`KIT/shell/split_pane.rs:211`) stores a ratio, has minimums but no maximum, steps in ratios, and has no commit callback. Kisa's splitter (`KR/primitives/splitter.ts:31-173`) is in whole points with minimum and maximum, saves on release, and Escape during a drag restores the start.

Build it with the state machine: `SplitDragConfig::points()` (`HL/split_drag.rs`) with `SplitDragEvent::{Press, Moved, Release, Cancel}` and effects `UpdateLive(f32)`, `Commit { value, changed }`, `Cancel { restore, .. }`; keys through `step_key(current: f32, ev: &KeyEvent, cfg: &SplitKeyConfig) -> SplitKeyOutcome` (`HL/split_drag/key.rs:112`), with Home and End for the limits.

```rust
el().key("sidebar-splitter").role("separator").orientation(Orientation::Vertical)
    .focusable(true).range_value(width as f64, min as f64, max as f64)   // EL/a11y/properties.rs:400
    .on_set_value(..).on_key(..).on_drag(..)
```

Round to whole points as Kisa does, and swap Left and Right in right-to-left layouts. Move the width through a `Live<f32>` and `live_width` (`EL/layout.rs:391`) if a full view run per pointer move is too slow.

## 9. Accessibility

| Kisa | Rune |
| --- | --- |
| `role`, name, description | `role(&'static str)`, `label`, `labelled_by(key)`, `description`, `described_by(key)` (`EL/a11y/properties.rs:16-53`) |
| `aria-rowcount`, `aria-rowindex` | `row_count(n)`, `row_index(i)`, 1-based (`EL/a11y/table.rs:9,28`) |
| `aria-multiselectable`, `aria-selected` | `multiselectable(true)`, `a11y_selected(bool)` (`properties.rs:127`; `EL/a11y/proxy.rs:58`) |
| `aria-current` | `current(Current::True)` (`properties.rs:187`) |
| `aria-disabled` but focusable | `aria_disabled(true)` (`properties.rs:103`) |
| `aria-expanded`, `-haspopup`, `-controls`, `-invalid` | `expanded`, `has_popup`, `controls`, `invalid` (`properties.rs:269,150,202,60`) |
| Live announcements | `Tx::announce(text, LiveRegion::Polite)` (`EL/tx/window.rs:323`), `live_region` |
| `sr-only` text | `label`/`description`, or `Tx::announce` |
| `aria-keyshortcuts` | No builder found. Put the shortcut in `description`, which the docs suggest (`properties.rs:40`) |

Mail list texts (`KR/components/mail/thread-list.tsx:308-312`): "N conversation(s) selected" and "Selection cleared".

Off-screen virtual rows are not in the accessibility tree. `row_count` and `row_index` tell the reader the real size, as Kisa does today.

## 10. Open points to prototype first

In this order; each decides something above.

1. A composer with `line_widget` spacers, inline code, one image pill and one variable pill, compared with the Electron composer.
2. `composer_html` against golden files from tiptap, including nested lists, a list inside a quote, and text output.
3. The mail list with 50,000 rows: `focus_group_active` + own `on_key`, drag-paint with auto-scroll, prepending while scrolled, and removal of the focused row.
4. The keymap: a bare letter in a field, Escape with the slash menu open, a dialog over the mailbox, and a remapped key taking effect without a restart.
5. The recipient hint's position after the draft text.
