# 05. Kisa shell, Settings and UI primitives: visual and behaviour spec

Read on 2026-12-22 from Kisa at `eefa09d2` and Rune at `d6b9a62`. Nothing here was checked against the running app: every number is derived from source.

**Paths.** `R/` = `apps/desktop/src/renderer/src/`, `C/` = `R/components/`, `UI/` = `C/ui/`, `SB/` = `C/shell/sidebar/`, `SET/` = `C/settings/`, `M/` = `apps/desktop/src/main/`, `RUNE/` = the Rune checkout. `ui-sdk/` = `apps/desktop/node_modules/@ui-sdk/core/dist/` in an installed Kisa checkout (this worktree has no `node_modules`).

**Notation.** Sizes are logical px (1rem = 16px). `12/19.5 500` = 12px text, 19.5px line, weight 500. "fg/10" = the token at 10% alpha. Light value first, then dark.

**Not covered here** (other readers): message list, reader, composer, search command bar contents, AI menus outside Settings, engine.

---

## 1. Tokens

### 1.1 Colours

Source `R/assets/main.css` L57-103 (light), L105-142 (dark). Hex values were computed from the oklch source; use the oklch source if Rune accepts it.

| Token                        | Light        | Dark         |
| ---------------------------- | ------------ | ------------ |
| background, sidebar          | `#f7f7f9`    | `#101011`    |
| foreground                   | `#0a0a0a`    | `#e7e7e9`    |
| card, popover                | `#ffffff`    | `#171717`    |
| card-fg, popover-fg          | `#0a0a0a`    | `#fafafa`    |
| primary                      | `#171717`    | `#e5e5e5`    |
| primary-fg                   | `#fafafa`    | `#171717`    |
| secondary                    | `#e6e7e9`    | `#1c1c1c`    |
| muted, accent                | `#e6e7e9`    | `#262626`    |
| secondary-fg, accent-fg      | `#171717`    | `#fafafa`    |
| muted-fg, ring, sidebar-ring | `#606060`    | `#a0a0a5`    |
| unread                       | `#3168b7`    | `#90b8ee`    |
| mail-star                    | `#b26a00`    | `#fac05c`    |
| destructive                  | `#e7000b`    | `#ff6467`    |
| destructive-fg               | = background | = background |
| border                       | `#e5e5e5`    | white 5%     |
| input                        | `#c2c4c8`    | white 15%    |
| sidebar-fg                   | `#3c3c40`    | `#c1c1c4`    |
| sidebar-accent               | `#e8eaec`    | `#242426`    |
| sidebar-accent-fg            | `#171717`    | `#fafafa`    |
| sidebar-border               | `#e5e5e5`    | white 8%     |

- A `/NN` modifier multiplies alpha. In dark, `bg-input/30` is therefore white at 4.5%, `bg-input/50` 7.5%, `bg-input/80` 12%.
- Destructive (oklch .577 .245 27.325 / .704 .191 22.216) lies slightly outside sRGB, so it is more vivid on a P3 screen than the hex.
- Fixed colours: emerald-500 `oklch(.696 .17 162.48)`, amber-500 `oklch(.769 .188 70.08)` (AI status dots, §8.4).
- Default border colour everywhere is `border`; default outline is `ring` (L145-146).

### 1.2 Radii (`--radius` = .825rem = 13.2px, L37-43, L68)

sm 7.92, md 10.56, lg 13.2, xl 18.48, 2xl 23.76, 3xl 29.04, 4xl 34.32. Corners are circular arcs, not continuous.

### 1.3 Type

- UI and headings: Geist Variable. Mono: Geist Mono Variable (L52-54). Bundle both.
- 12/16 (`text-xs`), 12/19.5 (`text-xs/relaxed`), 14/20 (`text-sm`), 16/24 (`text-base`), 20/28 (`text-xl`). Arbitrary sizes (`text-[13px]`, `text-[10px]`) inherit line height 1.5, e.g. 13/19.5, unless a parent sets one.
- `tracking-tight` −.025em, `tracking-wider` .05em.
- Text is antialiased (greyscale) in the shell: `C/shell/app-shell.tsx` L128.
- Text is not selectable by default (`main.css` L153); inputs and mail bodies are.

### 1.4 Shadows

- `shadow-xs` 0 1 2 black 5%.
- `shadow-md` 0 4 6 −1 black 10%, 0 2 4 −2 black 10%.
- `shadow-lg` 0 10 15 −3 black 10%, 0 4 6 −4 black 10%.

### 1.5 Scrollbars and scroll edge fade

- Ordinary scrollers: thin, transparent track, thumb = `border` colour, declared 5px wide with radius 5 (`main.css` L147-172). `scrollbar-width: thin` is also set, and in current Chromium it takes precedence over `::-webkit-scrollbar`, so the real width is the platform's thin bar. **Measure in the running app.**
- `scroll-fade-y` (`R/assets/utilities.css` L111-194): linear alpha mask at top and bottom. Fade size default `min(12% of height, 40px)`, overridden by `--scroll-fade-size`. Each edge's size grows linearly from 0 to full over the first (last) 96px of scroll (L186). It is scroll-driven, not timed.

### 1.6 Icons

lucide-react 1.91.0, 24 viewBox, stroke 2 unless noted, round caps and joins. Shell icons use 1.65 or 1.8 as listed below. Provider marks are SVG files in `R/assets/providers/` (apple, gmail, outlook); `C/accounts/account-provider-icon.tsx` L24-41. IMAP uses a lucide icon.

---

## 2. Motion

One rule from `R/lib/motion.ts` L3-16: Motion (JS) animations use `easeInOut` = cubic-bezier(.42,0,.58,1), never springs. Tailwind transitions default to 150ms cubic-bezier(.4,0,.2,1); `ease-out` is cubic-bezier(0,0,.2,1).

| What | Property | Duration, curve | Source |
| --- | --- | --- | --- |
| Buttons, badges, switch track | all | 150 default | `UI/button.tsx` L13, `UI/badge.tsx` L9 |
| Button press | scale to .97 | 150 default; not on popup triggers | `UI/button.tsx` L13 |
| Sidebar open or close | width 0 to saved width; panel right-aligned and clipped | 200 easeInOut; **only on toggle**, never on resize or first paint | `SB/sidebar-frame.tsx` L123-139 |
| Splitter line | opacity 0 to 1 | 150 default after 150 delay on hover; no delay on drag | L154 |
| Disclosure chevron | rotate 0 to 90 | 150 default | `SB/sidebar-row.tsx` L184 |
| Disclosure panel | height 0 to content, clipped | 150 default | L197 |
| Shortcut hint on a row | opacity in only | 150 default | L96 |
| Account reorder | layout position (y) | 200 easeInOut; not for the dragged row | `SB/sidebar-account-row.tsx` L183-185 |
| Dialog and backdrop | opacity; content also scale .95 | 100 default, both ways | `UI/dialog.tsx` L30, L53 |
| Popover, select, tooltip | opacity + scale .95 | 100 default, both ways, origin at the anchor | `UI/popover.tsx` L37-48, `UI/select.tsx` L69, `UI/tooltip.tsx` L102 |
| Menu, submenu | **none** | opens and closes at once | `UI/menu.tsx` L33-55 |
| Toast | translate, scale, opacity, height | 400 ease-out | `UI/toast.tsx` L43 |
| Toast countdown bar | scaleX 0 to 1 from the left | whole delay, linear | L116-123 |
| Toast countdown digits | rolling digits, downward trend | NumberFlow 0.6.2 defaults | L132 |
| Progress bar, progress ring | width, sweep | 300 ease-out | `UI/progress.tsx` L19 |
| Update ring | stroke offset | 300 ease-out | `C/updates/sidebar-update-button.tsx` L40 |
| Spinner, `animate-spin` | rotate 360 | 1000 linear, infinite | `UI/spinner.tsx` |
| Pulse (AI dot) | opacity 1, .5, 1 | 2000 cubic-bezier(.4,0,.6,1), infinite | `SET/ai-provider-row.tsx` L163 |
| Settings search hit | background | 300 | `UI/settings.tsx` L115 |
| Overlay scrollbar | opacity | 100 in, 200 out | `UI/scroll-area.tsx` L35 |
| AI button border | conic gradient rotation | 5000 linear, infinite | `UI/button.tsx` L9 |
| Add account step | opacity, x ±8 | 150 default, enter only | `R/account-setup/account-setup-app.tsx` L86-90 |
| Account picker (composer From) | chosen account's name: width 0 to auto, opacity | 220 easeInOut | `C/accounts/account-picker.tsx` L101-111 |
| Label badge remove × | width 0 to 12 | 150 | `C/mail/mail-label-badge.tsx` L41-96 |

**Theme changes are instant** for anything without a colour transition; buttons and badges fade over 150ms because they transition `all`.

### 2.1 Turning animations off

Two inputs, with different effects:

- **Settings > Animations off** adds `.reduce-animations`: every CSS animation and transition is `none` (`main.css` L187-192), and Motion is forced to reduced (`C/animations-provider.tsx` L16). Spinners stop. End states still apply: a pressed button jumps to .97.
- **OS reduced motion** with the setting on: Motion animations are reduced, and only CSS classes with a `motion-reduce:` variant change (toasts keep opacity only, the disclosure and update ring do not animate). Hovers, dialogs and spinners continue.

---

## 3. Primitives (`UI/`)

### 3.1 Button (`UI/button.tsx`)

Base L13: inline flex, centred, radius 10.56, 1px transparent border (background clipped inside it), 12/19.5 500, no wrap. Focus-visible: 2px `ring` ring. Disabled: opacity .5, no pointer events (unless focusable when disabled). Cursor is the arrow, never a hand (`main.css` L177-180).

| Variant (L17-30) | Rest | Hover | Open popup |
| --- | --- | --- | --- |
| default | primary / primary-fg | primary/80 | same |
| outline | input/20 (dark input/30), no visible border | input/50, text fg | muted, text fg |
| secondary | secondary / secondary-fg | secondary/80 | secondary |
| ghost | transparent | muted (dark muted/50), text fg | muted, text fg |
| destructive | destructive/10 (dark /20), text destructive | /20 (dark /30) |  |
| link | text primary | underline, offset 4 |  |
| ai | card fill inset 1px over a 200%-wide rotating conic gradient (primary, secondary, accent, primary); glow 0 0 8 primary 8% | glow 0 0 12 primary 14%; fill 94% card + accent |  |

In dark, the outline button probably shows no fill change on hover: `dark:bg-input/30` and `hover:bg-input/50` have equal specificity, so source order decides. **Uncertain; check in the app.**

| Size (L33-41) | Height | Padding x | Icon | Notes |
| --- | --- | --- | --- | --- |
| default | 28 | 8 (6 on a marked icon side) | 14 | gap 4 |
| xs | 20 | 8 (6) | 10 | radius 7.92, 10px text |
| sm | 24 | 8 (6) | 12 |  |
| lg | 32 | 10 (8) | 16 |  |
| icon / icon-xs / icon-sm / icon-lg | 28 / 20 / 24 / 32 square | 0 | 14 / 10 / 12 / 16 | icon-xs radius 7.92 |

### 3.2 Other controls

| Primitive | Spec | Source |
| --- | --- | --- |
| Toggle | Button look. Pressed default = primary fill; pressed secondary; pressed ghost. Group gap 4 | `toggle.tsx` L20-23, L88 |
| Input | h28, px 8, py 2, radius 10.56, fill input/20 (dark /30), 12/19.5 at window width ≥768, else 14/20. Focus 2px ring. Invalid ring destructive/20 (dark /40). Placeholder muted-fg | `input.tsx` L7 |
| Input group | h28, same fill; addons 12 500 muted-fg, icon 14; buttons 20 or 24 | `input-group.tsx` L20-79 |
| Textarea | min-h 64, p 8 | `textarea.tsx` L13 |
| Field | label 12/19.5 500; label-control gap 8; description 12/18 muted-fg; error 12/19.5 destructive; group gap 16; set gap 16; legend 500, mb 8 | `field.tsx` L27-208 |
| Switch | 28x18 pill, 1px transparent border, checked primary, unchecked input (dark input/80). Thumb 14, shadow-xs, colour primary-fg (dark unchecked: foreground); travel 12px in 150ms. Hit area extends 12px x, 8px y | `switch.tsx` L16-21 |
| Checkbox | 16, radius 4, fill input/50 (dark /80), checked primary, check 14, check appears without a transition | `checkbox.tsx` L20-25 |
| Radio | 16 round, dot 8 | `radio.tsx` |
| Select trigger | h28, pl 8, pr 6, gap 6, input/20 (dark /30, hover /50), chevron-down 14 muted-fg | `select.tsx` L30-39 |
| Select list | opens **over** the trigger with the chosen item aligned on it; min width = trigger; item pr 32, check at right 8 | L60-89 |
| Tabs | tab h32, px 8, gap 10, 13px, muted-fg; hover muted (dark /50) and fg; selected muted (vertical list: sidebar-accent), fg, 500; icon 16; inset focus ring; list gap 2 | `tabs.tsx` L18-44 |
| Badge | h20, px 8, pill, 10px 500, gap 4, icon 10. Variants default, secondary, destructive, outline, ghost, link as the button's | `badge.tsx` L9-24 |
| Badge `count` | h16, min-w 16, px 4, fg/10, text fg/80, tabular digits | L16-17 |
| Kbd | h20, min-w 20, px 4, radius 13.2, 10px 500 muted-fg, fill muted. In a tooltip: radius 7.92, fill background/20 (dark /10) | `kbd.tsx` L14 |
| Separator | 1px border colour | `separator.tsx` |
| Spinner | lucide Loader2, 16 | `spinner.tsx` |
| Progress bar | track h4 | `progress.tsx` L32 |
| Progress ring | 16; annulus mask 60% to 62%; track at 25% opacity; conic fill; unknown value = 25% arc spinning | L75-93 |
| Avatar | 32 (lg 40, sm 24), radius 13.2, fallback muted | `avatar.tsx` L28, L51 |
| Alert | radius 13.2, 1px border, px 8 py 6, gap 2, icon 14, card fill | `alert.tsx` L14 |
| Empty | centred, gap 16, p 24; media tile 32 muted radius 10.56, icon 16, mb 8; title 14 500 tight; description 12/19.5 muted-fg | `empty.tsx` L19-76 |
| Overlay scrollbar | 10px lane, 2px padding, thumb fg/25, hover or drag fg/40 | `scroll-area.tsx` L35-50 |
| Toolbar | gap 2, separator h16, mx 4 | `toolbar.tsx` L20-45 |
| Combobox, item, trigger menu | see files; trigger menu max-h 160, min-w 224 | `combobox.tsx` L32-93, `item.tsx` L41-52, `trigger-menu.tsx` L33-62 |
| Date picker | field h28; popover p 12; day cell 24 | `date-picker.tsx` L41-132 |
| Colour picker | area h144, slider h12, thumb 14 with a 2px white border, round 14 swatches | `color-picker.tsx` L21-101 |

### 3.3 Popups

- **Shared list** (`popup-styles.ts` L4-7): popover fill, 1px ring fg/10, radius 13.2, p 4, shadow-md, scrolls when taller than the space available. Item: min-h 28, gap 8, radius 10.56, px 8 py 4, 12/19.5, icon 14, highlighted fg/10 with accent-fg, disabled opacity .5.
- **Menu** (`menu.tsx`): min-w 128, width at least the trigger's, below-start, offset 4 (L33-55). Group label 12 muted-fg px 8 py 6 (L63). Check and radio items pr 32 with the check at the right (L86-111). Separator 1px fg/5, mx −4, my 4 (L122). Submenu chevron-right at the end (L138-142).
- **Popover** (`popover.tsx` L37-48): w 288, p 10, gap 16, radius 13.2, offset 4. Losing window focus does not close it (L22).
- **Command list** (`command.tsx`): radius 18.48, p 4; search h32, input/20, gap 6, icon 14 stroke 1.65 (L78); list max-h 288 (L101); empty py 24 (L113).
- **Tooltip** (`tooltip.tsx`): **no delay** (L23), side top, offset 4, inverted (fill foreground, text background), radius 10.56, px 12 py 6, 12/16, max-w 320, gap 6; right padding 6 when it ends in a Kbd (L102). Arrow 10px square rotated 45, radius 2 (L108). Pressing the trigger closes it with no exit transition (L56-64). Escape closes it without swallowing the key (L37-45).

### 3.4 Dialog

- Backdrop black/80 with a 4px backdrop blur (`dialog.tsx` L30).
- Content centred, width window − 32, **max 384** unless overridden, popover fill, ring 1px fg/10, radius 18.48, p 16, gap 16, 12/19.5 (L53).
- Close: ghost icon-sm at top 8, right 8, icon X (L59-72). Header gap 4 (L78). Footer right-aligned, gap 8, each button min-w 64 (L84). Title 14/20 500 (L107). Description 12/19.5 muted-fg; links underlined, offset 3 (L118).
- Escape and a backdrop press close it. Focus is trapped and returns to the opener. While a dialog is open, all application shortcuts are paused (`docs/architecture/hotkeys.md`, "Interaction layers").
- Alert dialog: the same look, gap 12, no close button, backdrop press does not close (`alert-dialog.tsx` L32-61).

### 3.5 Settings rows (`settings.tsx`)

- Page: max-w 768, centred, sections gap 32 (L20). Section gap 12 (L37). Section title 14/20 600, pl 20 (L73). Section description 14 muted-fg, max-w 672 (L90).
- Rows card: card fill, 1px border, radius 18.48, 1px dividers (L98). Row: min-h 64, px 20 py 14, gap 24, content left, actions right (L115). Content gap 4 (L164). Title 14 500 line 1.375 (L181). Description 14 muted-fg line 1.375 (L198). Actions gap 8 (L215).

---

## 4. Windows

| Window | Default | Minimum | Title | Source |
| --- | --- | --- | --- | --- |
| Main | 900x670 | 860x560 | Kisa | `M/window/window-state.ts` L10-42 |
| Thread | 760x720 | 520x420 | "Conversation — Kisa" | L43-47, `M/window/create-window.ts` L180 |
| Attachment preview | 920x760 | 520x420 | file dependent | L33-37 |
| Add account | 440x600 fixed | same | "Add account — Kisa" or "Sign in again — Kisa" | `M/auth/account-setup-window.ts` L43, L181-192 |

- Common (`M/window/browser-window.ts` L35-64): hidden titlebar, overlay height **42**, macOS traffic lights at (18, 14) (`shared/window-chrome.ts` L1-5), Windows and Linux caption symbols `#f5f5f5` on transparent, menu bar auto-hidden, background `#121212`, created hidden and shown when ready.
- The caption symbol colour never changes with the theme, so in light mode the symbols are nearly invisible. That is an existing defect. **Decision: follow the theme** (`Cx::caption_color`).
- Size, position and maximised state persist per window type in the user data folder. A position is reused only if at least 100px of the window is on a screen (L8).
- Thread windows: one per account + thread; opening it again restores and focuses the existing one (`create-window.ts` L148-173).
- Closing the main window with "Run in background" on hides it (L127-136); on macOS the Dock icon also hides once no window is visible, elsewhere the taskbar entry goes (`M/window/window-visibility.ts`). Otherwise closing destroys it.
- **Add account**: a macOS sheet offset 42 below the main window's top, elsewhere a modal child window with a 42px strip (`account-setup-window.ts` L167-192). Only one: a second request focuses it, or replaces it when it was opened for something else and is not submitting (L152-165).

### 4.1 Tray, menus, badges

- Tray exists while "Run in background" is on: template image 14px high (macOS), 16px elsewhere, tooltip "Kisa", items "Open Kisa" and "Quit" (`M/window/tray.ts` L32-46).
- Application menu: App (macOS), File, Edit, View (Actual Size, Zoom In, Zoom Out, separator, Full Screen; dev tools in development), Window. **No Reload**, because its keys are reply shortcuts (`M/app/application-menu.ts` L6-36).
- Text context menu, native: Undo, Redo, separator, Cut, Copy, Paste, Paste and Match Style, Delete, separator, Select All; for selected read-only text Copy, separator, Select All (`M/window/native-context-menu.ts` L13-34).
- Unread badge on Dock or launcher; on Windows a 16px overlay drawn with a 3x5 pixel font at scale 2, capped at 99+ (`M/app/unread-badge.ts` L1-19).
- Indexing progress is mirrored to every window's taskbar or Dock progress bar (`M/app/native-mail-index-progress.ts` L11-23).

### 4.2 Quit

`M/index.ts` L107-151. On the first quit request the renderer shows the closing overlay and the tray goes. Then four stages run in order, each limited to 10 s: (1) stop categorisation, stop an import, **send held messages**; (2) stop scheduled mail; (3) stop the engine; (4) flush settings, close the database. Then the app exits.

---

## 5. Shell layout

`C/shell/app-shell.tsx` L125-172: a row of [sidebar][content column]. The content column is a 42px titlebar above a scrolling main area. Main has `scroll-fade-y`, except on `/compose` and `/scheduled`, which scroll themselves (L157-160).

### 5.1 Titlebars

- Height 42, whole strip drags the window; controls opt out (`main.css` L212-239).
- Padding is max(8, window-control inset) on each side. With the sidebar open, the sidebar strip takes the leading inset (right padding 8) and the content titlebar takes the trailing inset (left padding 0). With it closed, the content titlebar takes both (L220-234).
- **Sidebar strip** (`SB/app-sidebar.tsx` L90-111): gap 8. Hide sidebar button; "Kisa" 14/20 600 tracking −.025em in fg; back and forward pushed to the right.
- **Content titlebar** (`C/shell/titlebar.tsx` L43-71): background fill, above content, gap 8. With the sidebar closed, a gap-4 group first: Show sidebar, back, forward, New email. Then the slot (flexible; each view fills it), then the indexing button.
- **Page titlebar** (`C/shell/page-titlebar.tsx` L26-41) for Templates, Scheduled, New email: pl 16, gap 12, h1 14 500, actions gap 4.

Buttons (`C/shell/shell-buttons.tsx`), all ghost 28 with a 16 icon stroke 1.65, muted-fg, fg on hover, tooltip below with the shortcut:

| Button | Icon | Label |
| --- | --- | --- |
| Sidebar | PanelLeftClose / PanelLeftOpen | "Hide sidebar" / "Show sidebar" |
| History | ArrowLeft / ArrowRight | "Go back" / "Go forward"; disabled but focusable when there is nowhere to go |
| New email, titlebar | SquarePen, 28 | filled primary while open; tooltip "New email" / "Close new email" |
| New email, sidebar | SquarePen, 32 | quiet; sidebar-accent fill while open |

Focus: hiding the sidebar moves focus from its toggle to the titlebar's toggle and back (`app-shell.tsx` L105-123). Hiding it also ends any search results in the list (L75-84).

### 5.2 Breadcrumb (`C/mail/mailbox-breadcrumb.tsx`)

- pl 16 beside the sidebar, 0 when it is hidden. 14/20, gap 8, no wrap.
- Scope crumb (L93-123): 16px icon (House for all accounts, else the provider) + scope name, gap 8. Click opens that Inbox. With a conversation open **and** the slot ≤672px wide, only the icon shows.
- Mailbox or label path crumbs (L124-172), at most 192 wide each, fg on hover, radius 7.92 for focus; the separator is "/" in muted-fg/70, px 2 (L24-33). Parent label crumbs open that label. The last crumb is 14 500 plain text, or a back button while a conversation is open.
- Conversation subject: h1 14 600, truncated, "(No subject)" when empty (L174-188).
- View actions follow at the right: gap 4, pl 12 (L192-195).

### 5.3 Indexing button (`C/mail/titlebar-index-button.tsx` L45-141)

Shown only while an account indexes. Ghost, px 8: progress ring + percentage, or "Indexing" while unknown. Tooltip w 352, px 12 py 10, gap 12:

- "Indexing your mail" 500.
- Per account: address and "{n}% · {time left}" at 60% opacity; a 2px bar (track background/20, fill background); "{x} / ~{y} emails indexed" or "Checking the mailbox total…"; "{n} conversations checked · back to {Month YYYY}".
- "Updating local mail and search. After the complete scan, mail removed from the server is cleared locally. You can keep reading while this runs."

---

## 6. Sidebar

### 6.1 Frame

- Default width 264, min 160, max 360, rounded to whole px (`SB/sidebar-preferences.ts` L78-95). The real minimum is measured so the strip's last button fits with all insets (`SB/sidebar-frame.tsx` L33-51).
- Fill sidebar, 1px right border sidebar-border.
- Splitter: 7px hit area centred on the edge, resize cursor, 2px `ring` line on hover (after 150ms), focus and drag. Double-click resets to 264. Arrow keys move 16 (L18, L149-173). The width is saved on release.
- Closed: width 0, content inert but still laid out at full width, so it slides rather than reflows (L123-146).

### 6.2 Order, top to bottom (`SB/app-sidebar.tsx` L90-171)

1. Strip (§5.1).
2. Search row, padding 8.
3. Scrolling nav: px 8, pt 4, pb 8, section gap 16, edge fade **12px**. Favorites, then Scheduled (only when something is scheduled or its page is open), then accounts. Rows in a list have a 2px gap.
4. Footer: padding 8, gap 4. Settings, Templates at the left; Update, Add account at the right.

### 6.3 Search row (`SB/sidebar-mail-search.tsx` L95-149)

Height 32, gap 4. A ghost button filling the width: Search icon 16 stroke 1.65, gap 10, px 8, 14/20 400 muted-fg, label "Search" or the current query. While results fill the list, the group is sidebar-accent with a clear button ("Clear search results"). Then the unread toggle (ListFilter, stroke 1.8, 32px, primary fill when on; `SB/sidebar-unread-toggle.tsx` L29-38) and New email. The button opens the search bar over the window. Results end when the mailbox view is left (L56-63).

### 6.4 Row anatomy (`SB/sidebar-row.tsx`)

- Height 32, full width, radius 10.56, px 8, gap 10, 13/19.5. Icon 16.
- Rest: transparent, sidebar-fg, 400. Hover: sidebar-accent/65, sidebar-accent-fg. Current: sidebar-accent, sidebar-accent-fg, **500**. An open disclosure does not look filled (L20-23).
- Trailing: count badge, then a chevron 14 muted-fg when the row discloses.
- Count badge (L150-169): `count` badge, "99+" above 99, nothing for 0. Scheduled attention uses destructive fill with destructive-fg. The accessible name carries the exact number: "{label}, {n} unread".
- While the shortcut hints are revealed, the first `Mod` shortcut as a Kbd **replaces** the trailing content (L85-101).
- Tooltip: right side, offset 10, column gap 4: label + shortcut, then detail lines at 70% opacity (L128-139).
- Disclosure panel extends 2px past the rows so focus rings are not clipped (L190-199).

### 6.5 Rows

| Row | Icon | Indent (pl) | Behaviour | Source |
| --- | --- | --- | --- | --- |
| Favorite label | Tag, tinted with the label colour | 8 | opens that account's label; address in the tooltip, and as 11px muted text (max 80) when two favorites share a name; hover star removes it | `favorites.tsx` L65-131 |
| Scheduled | CalendarClock | 8 | toggles the page; red count; tooltip "{n} need attention" | `sidebar-scheduled-row.tsx` L19-33 |
| All accounts | House | 8 | opens the combined Inbox; no children | `sidebar-accounts.tsx` L108-143 |
| Account | provider or status | 8 | §6.6 | `sidebar-account-row.tsx` |
| Starred, Sent, Spam, Trash | Star, Send, ShieldAlert, Trash2 | 28 | toggles: choosing the current one returns to Inbox | `sidebar-scope-mailboxes.tsx` L22-101 |
| Labels | Tags | 28 | discloses labels; hidden without labels; when closed its badge counts unread conversations carrying any label once | `sidebar-scope-labels.tsx` L156-171 |
| Label | Tag, tinted | 42, 56, 70, 84 by depth | toggle, as above; full path in the tooltip when nested; hover star | L25-110 |

File names are relative to `SB/` (`favorites.tsx` is `sidebar-favorites.tsx`). Favorite star (`SB/sidebar-favorite-toggle.tsx` L41-62): absolute at right 6, centred, hidden until row hover or focus; mail-star colour and filled when on. Favorites have no reordering; they keep the order they were added.

### 6.6 Account row (`SB/sidebar-account-row.tsx`)

- Icon by status, in this precedence (L68-124): syncing = spinner; sign-in refused = CircleAlert destructive; indexing = progress ring in primary (spinning arc while unknown); else the provider icon.
- Tooltip details: display name; "Cannot sign in. See Settings."; "Indexing mail" or "Indexing mail — {n}%" (L241-259). Trailing: unread count, chevron.
- **Click** (`C/shell/shell-navigation.ts` L116-143): away from this Inbox, opens it and expands. On this Inbox, toggles the mailboxes. On this Inbox with a conversation open, closes the conversation and leaves the expansion.
- Current state: the account row is current only while its Inbox shows, or while its children are hidden. Never two current rows (L91-114). A favorite showing the same label takes the current state (`useIsHeldByFavorite`).
- **Reorder**: hovering the 16px icon swaps it for GripVertical with a grab cursor; a plain click there acts as the row. Drag starts after 3px (`ui-sdk/foundation/drag-and-drop/pointer.js` L266-268), moves vertically only, dragged row has the sidebar fill, radius 10.56 and sits on top; siblings slide 200ms (L177-225). Keyboard: Space or Enter on the handle picks up, arrows move, Escape cancels; positions are announced. The order drives `Mod+2..9`.

### 6.7 Footer

- Settings, Templates (Files icon, 1.8): 32px ghost buttons, muted-fg, tooltip above. Templates toggles its page.
- Add account: Plus 1.8, tooltip above (`SB/sidebar-add-account-button.tsx` L31-53).
- **Update button** (`C/updates/sidebar-update-button.tsx`): 32px circle. Idle is muted-fg; once an update exists it is filled sidebar-accent.

| State | Icon | Label (`R/updates/update-view.ts` L42-74) | Click |
| --- | --- | --- | --- |
| unsupported | hidden |  |  |
| idle | RefreshCw 16/1.8 | "Check for updates" | check |
| checking | the same, spinning | "Checking for updates…" | nothing |
| available | Download + 6px dot at top −2 right −2, 2px ring | "Download update {v}" | download |
| downloading | Download inside a ring (r 14, 1.5 stroke, track 20%, round cap, from 12 o'clock) | "Downloading update ({n}%)" | nothing |
| ready | RotateCw + 10px check disc at bottom −4 right −4 | "Restart to install update {v}" | confirm |

Confirm: "Install update now?" / "Kisa will close and restart to install version {v}." / "Install and Restart". Failure toasts: "Could not check for updates" + "Please try again later."; "Could not download the update" and "Could not install the update" + "Please try again." (`R/updates/use-update-actions.ts` L30-77). A manual check reports: "You're up to date" / "No update is available right now."; "Update found" / "Version {v} is available to download." or "Downloading version {v}."; "Update ready" / "Version {v} can be installed now." (`update-view.ts` L136-168). Checks run 3 s after start, then hourly (`M/updates/updater.ts` L16-17).

### 6.8 Shortcut hints

Holding `Mod` **alone** for 400ms reveals each row's `Mod` shortcut; another key first cancels; once shown they stay until `Mod` is released (`R/hotkeys/use-hotkey-hints-revealed.ts`). Only while the app scope is active.

---

## 7. Navigation

- Places: mailbox{account or all, mailbox or label}, scheduled{account or all}, workspace{/compose or /templates} (`C/shell/shell-history.ts` L41-55). In memory only, at most 50 (L39).
- A new place drops the forward entries, like a browser (L88-109). Back and forward skip the place on screen and places that no longer exist: disconnected account, missing label, Scheduled when nothing is scheduled (L115-201). A step in progress is "pending" so arriving does not record twice (L140-157).
- The scope changes only if the target needs another, so returning from Templates keeps the open conversation (L218-254).
- Opening a workspace that is already open returns to the view it replaced. Leaving a new email for another workspace remembers what the email was written over (`shell-navigation.ts` L14-37).
- Mailboxes and labels other than Inbox are toggles back to Inbox (L78-89).
- Previous and next account wrap through All accounts, in sidebar order.

Shell shortcuts (defaults; `R/hotkeys/commands.ts` L52-163; the user can change them all, up to four each): New email `C` / `Mod+N`; Search `/` / `Mod+K`; Inbox `I`; Unread `U`; Starred `*`; Sent `Shift+S`; Spam `!`; Trash `T`; Back and Forward `Mod+[` `Mod+]`; Sidebar `Mod+\`; Scheduled `Mod+Shift+S`; Templates `Mod+Shift+T`; Undo `Mod+Z` / `Z`; Settings `Mod+,`; accounts `Mod+1..9`, `Alt+↑↓`; clear search `Mod+Shift+K`. Full tables, scopes and layer priorities: `docs/architecture/hotkeys.md` L78-204 and `R/hotkeys/layer-model.ts`. Display: symbols on Apple ("⇧⌘U"), words elsewhere ("Ctrl+Shift+U"); extra keys joined by "or" at 75% opacity (`R/hotkeys/hotkey-hint.tsx`).

---

## 8. Settings dialog (`SET/settings-dialog.tsx`)

### 8.1 Frame

- Width window − 48, max 1152. Height window − 108 (2 × (42 + 12)), max 864. Background fill, no padding, radius 18.48 (L399-401).
- **Nav** (L167-299): w 224, sidebar fill, right border, px 8 pb 8 pt 12, gap 8. Search field h32, 13px, placeholder "Search", Kbd hint while empty. Tabs: General (Settings2), Shortcuts (Keyboard), AI writing (Sparkles), Data (Database); heading "Accounts" 12 500 muted-fg, pt 16 pb 4; one tab per account (provider icon + address); then "Add account" (Plus), h32 13px muted-fg.
- **Header** (L302-320): h48, bottom border, pl 40 pr 8, gap 8: "Settings" 14 400 muted-fg, "/", page name 12/19.5 500, close button 28.
- **Panel** (L57-58): px 40, pt 32, pb 48, edge fade; a new page starts at its top.
- The selected page is kept in memory while the window lives (L368-380). Focus starts on the selected tab, or on the shortcut filter when opened with "Keyboard shortcuts" (L384-410). `Mod+,` only opens; Escape closes.

### 8.2 Search

Typing replaces the tabs with results; "No settings match" when empty. A result is min-h 32, 13px, with its page name at the right in 12 muted-fg; shortcut results stack "Page · Group" below (L196-231). Titles, search terms and availability: `SET/settings-search.ts` L77-215; ranking L291-327. Choosing one opens its page, scrolls the row to the centre (smooth unless motion is reduced), focuses it and highlights it (muted) until focus leaves (`SET/settings-search-target.tsx` L28-68). `/` or `?` focuses search from outside a text field. Escape clears the query, then closes.

### 8.3 General (`SET/settings-general-page.tsx` L48-195)

| Section | Row | Description | Control |
| --- | --- | --- | --- |
| Appearance | Theme | "Choose how the app appears" | menu: Light, Dark, separator, System (`C/shell/mode-toggle.tsx`) |
|  | Animations | "Turn off animations and transitions to reduce lag." | switch |
| System | Launch at login | "Start Kisa when you sign in to your computer." or "Allow Kisa in System Settings to finish enabling this." | switch |
|  | Run in background | "Keep Kisa running in the system tray after closing the window so mail notifications continue." | switch |
|  | Updates | "Check whether a newer version is available" | secondary button: "Check for Updates", "Checking", "Downloading", "Download Update", "Install Update", "Unavailable" (`update-view.ts` L77-134) |
| Conversations | Always open threads in new windows | "Open conversations in their own window instead of over the mailbox." | switch |
| Sending | Undo send | "Wait this long before a message leaves, so you can take it back. Quitting Kisa sends it at once." | menu: Off, 5, 10, 20, 30 seconds (`SET/settings-undo-send-row.tsx` L24-58) |

Then the versions line (`C/shell/versions.tsx` L12-18): centred bulleted list, 12/16, 45% opacity, gap 20, p 8: "Kisa v…", "Electron v…", "Chromium v…", "Node v…". Defaults (`shared/ipc/app.ts` L15-55): animations on, thread windows off, background on, undo send 10 s, image retention 90 days. Theme default **dark**, stored under `vite-ui-theme` (`C/shell/theme-provider.tsx` L22-26); System follows the OS live and drives native controls.

### 8.4 AI writing (`SET/settings-ai-page.tsx`)

- Loading and failure: "Loading AI settings…" / "AI settings are unavailable" + "Try again" (L44-66).
- **Provider**, "Use an existing CLI subscription for replies, draft cleanup, and categorization.", with a refresh button (L82-112). A radio list of Codex, Claude, OpenCode. Row (`SET/ai-provider-row.tsx` L141-203): selected fill muted/25; radio; 16px logo with an 8px status dot at its top left (2px card ring, pulsing while loading); name 14 500; "v{version}" 12 mono; status line; model menu; reasoning menu when the model has options. A provider cannot be chosen until it has a selected, available model.
- Status copy (`SET/ai-settings-view.ts` L117-174): "Not found" / "CLI not detected on PATH." (red); "Authenticated as {email}" or "Authenticated" (green); "Not authenticated" / "Sign in with the provider CLI to use it." (amber); available without proof: "Installed and ready, but authentication could not be verified." (green); "Needs attention" / "The provider status could not be verified." (amber).
- Model menu "Choose model"; OpenCode models are grouped in submenus by vendor (L34-93). Reasoning menu starts with "Default" (`SET/ai-provider-selectors.tsx` L100-200).
- **Instructions**: "Reply instructions" / "Controls how AI-drafted replies should be written."; "Draft cleanup instructions" / "Controls how AI should improve a draft." Each opens a 576px dialog with a mono 12px editor, min-h 288, Cancel and Save (`SET/ai-instructions-dialog.tsx` L58-86); placeholders are the defaults in `shared/ai-instructions.ts`.
- Everything else saves at once (`SET/use-ai-settings.ts`).

### 8.5 Data (`SET/settings-data-page.tsx` L60-150)

- **Import database**: "Restore an existing Kisa database using its recovery key"; button Upload "Import". While running, the description is the progress text: "Copying the database into a safe staging area…", "Checking the database and recovery key…", "Preparing the restart-safe handoff…", "Ready—restart Kisa to activate the imported database." (`SET/use-settings-database.ts` L22-27).
- **Recovery key**: "Export the portable key needed to recover this encrypted database"; Download "Export key" / "Exporting…".
- **Imported database waiting** row, when one waits: copy, "Discard import", "Restart now" or "Quit now" (`SET/settings-database-pending-import-row.tsx` L23-93). Discard confirms (L44-57 of the page).
- **Import screen** (`SET/settings-database-import-dialog.tsx`): covers the window, background fill, column max 512, gap 20: "Import database", explanation (L73-75), two file rows ("Database", "Key") that accept a click or a dropped file, Cancel, "Start import". Running: spinner 20, "Importing database", progress. Wrong file: "Drop a .sqlite, .sqlite3, or .db database" / "Drop a .kisa-key recovery key". Toasts: L90-335 of `use-settings-database.ts`.
- If activation failed at the last start, a message box: "The imported database was not activated" with one of two details (`M/app/import-activation-notice.ts` L8-19).
- **Images**: "Keep images from opened emails" / "Images sent inside an email are saved when you open it, so it opens without downloading them again. Images from emails you have not opened for this long are removed."; 30 days, 90 days, 1 year, Forever (`SET/settings-inline-images-row.tsx` L24-64).

### 8.6 Shortcuts (`SET/settings-shortcuts-page.tsx`)

- Fixed bar (L229-287): h32 field "Search actions or keys" (13px), a filter menu (All shortcuts, Customized, Unassigned, each with its count; w 208), and "Reset all" (RotateCcw) when anything is changed. Enter with one result opens it; Escape clears.
- Groups (`R/hotkeys/groups.ts`) as rows cards, page gap 24. Row (L133-158): min-h 44, px 20 py 8, 14 400, "Custom" 12 muted-fg, a pencil on hover, keys at the right up to 55% wide. Keys: h22, min-w 24, px 6, 12px, 1px border, radius 10.56, joined by "or" (`SET/shortcut-keys.tsx` L14-27).
- Reset confirm: "Restore all default shortcuts?" / "Your custom shortcuts will be removed and unassigned actions will get their original keys back." / "Restore defaults" (destructive). Failure: "Couldn’t reset shortcuts. Try again." Empty: "You’re using the default shortcuts." or "No shortcuts match your filters." + "Show all shortcuts".
- Accounts note: "Numbers follow the sidebar order. Sender shortcuts apply to new emails."
- **Editor** dialog, 448px, p 20, gap 20 (`SET/shortcut-editor.tsx`): recorder fields h40, centred 14 500; "Press a new shortcut in a field. Press Escape to cancel."; "Add shortcut" (max 4); "Reset to default"; a conflict block naming the other action, with Save becoming "Reassign"; "Couldn’t save shortcuts on this device. Try again." (L212-339). Validation messages: `R/hotkeys/bindings.ts` L229-267, `R/hotkeys/keymap.ts` L48-64.
- Stored per device, per platform, only the changes: key `kisa.shortcuts.v1` (`R/hotkeys/preferences.ts`).

### 8.7 Account page (`SET/settings-account-page.tsx` L37-138)

Header: 40px avatar with the provider icon, display name 14 600, address 14 muted-fg. Sections Mail, Labels, Sync, then Disconnect alone.

| Row | Description | Control |
| --- | --- | --- |
| Sender name | "Shown as who mail from this account is from. Leave it empty to send with the address alone." | 224px field, placeholder "No name", saves 500ms after typing stops, on blur and on close (`settings-account-name-row.tsx` L21, L82-184) |
| Email signature | "Add an image, role, and links to outgoing mail from this account." or a summary | opens §8.8 |
| New email notifications | "Show a system notification when new unread mail arrives for this account." | switch |
| Automatic categorization | "Add up to three existing labels when they are a good fit for a new conversation. Kisa sends bounded email context and this account's label names to the AI provider chosen in AI writing." + a red warning while AI is unavailable | switch |
| Labels | "Loading labels…" or "{n} labels of your own · last synced: {date}", then the label badges (max 192 wide; click edits, × deletes) | "Create label" (Plus), "Sync" |
| System labels | "Show the labels your mail service assigns itself, such as Inbox, Sent and Important, on threads from this account." | switch |
| Mail sync | by state: `R/mail/mail-index-progress-view.ts` L6-28 | "Sign in again" (KeyRound, primary) when refused; "Sync now" |
| Disconnect | "Sign out and delete everything stored for this account on this device." | destructive "Disconnect" |

Confirmations (exact text in the files):

- Delete label (`settings-account-labels-row.tsx` L79-160): label totals are refreshed **before** asking, so the count is right. "Delete label?" / name / "{n} threads have this label. Deleting it removes the label from those threads and from the mail server; for an iCloud or IMAP folder, its mail moves to Archive first. This action is not reversible."
- Sync now (`settings-account-reindex-row.tsx` L59-69): "Check for new mail now?" / "Kisa will check the mail server for new mail and changes now. It already keeps this account up to date on its own, so nothing is downloaded again or deleted."
- Disconnect (`settings-account-disconnect-row.tsx` L69-86): full text there. Success: "Disconnected {address}" / "Its downloaded mail was deleted from this device."

**Label dialog** (`C/mail/label-dialog.tsx`): 448px; "{Add a label for|Update the label for} {account}. The label also changes on the mail server."; placeholder "Receipts"; colour field = 256px popover with picker, eyedropper "Pick from screen" and shuffle "Random color" (`C/mail/label-color-field.tsx` L43-130).

### 8.8 Signature editor (`SET/email-signature-dialog.tsx` L658-842)

- 960x640, limited to the window; no outer padding. Header px 20 py 16: "Email signature" / "Added to mail you send from {address}. You can remove it from any draft."; segmented **Card | Freeform**; "Copy from…" menu (240px) when another account has a signature.
- Segmented track: muted fill, radius 13.2, p 2, gap 2; option h24 px 10, chosen = background + shadow-xs (dark fg/15) (`SET/signature-controls.tsx` L10-19).
- Two panes at 1.15 : 1, each scrolling itself: form at the left, live preview at the right.
- **Card**: Layout (three tiles with small glyphs: Split, Stacked, Minimal); Image (choose, replace, remove; style Circle, Rounded, Logo; size S, M, L; link; accent colour); Details (Name, Role, Company, Company website; two columns); "Info & links" (a sortable list; "Add item": Website link, Email address, Phone number, Plain text, GitHub, LinkedIn, X, Booking link; max 8); Footer note. Limits: `shared/email-signature.ts` L4-14.
- **Freeform**: the full rich text composer, min-h 192, placeholder "Best, / Your name", "{n}/10,000" counter, "Reduce the formatting to save." above 100,000 HTML characters.
- **Preview**: light and dark toggle for the sheet only, "Thanks for the update — see you Thursday." above the rendered signature, or "Add your name, an image or links to see your signature here."; switch "Include on replies & forwards".
- Footer px 20 py 12: Clear, "Links need a valid http:// or https:// address.", Cancel, Save / "Saving…".

---

## 9. Confirm dialog (`C/confirm-dialog.tsx`)

- An alert dialog (384px). The description can start with a subject line in fg 500, gap 8 (L74-79). Defaults "Cancel" and "Confirm" (L134-137); Cancel is secondary, confirm is default or destructive.
- Initial focus (L115-125): the typed-text field if any; **Cancel for destructive actions**; otherwise the confirm button.
- Typed confirmation (L169-213): "Enter this text to confirm:", an xs outline button that copies the text, and a field; confirm stays disabled until it matches exactly; Enter confirms.
- It activates the `blocking` layer: no product shortcut runs (L239).

## 10. Toasts and Undo

### 10.1 Toast (`UI/toast.tsx`)

- Region: bottom right, 24 from both edges, w 356, max window − 48 (L38). Radius 13.2, 1px border, popover fill, p 16, gap 8, 13/19.5, shadow-lg.
- Icon 16 in the text colour (not tinted): success CircleCheck, error OctagonX, info Info, warning TriangleAlert, loading Loader2 spinning (L26-33). Title 500; description muted-fg, max 3 lines. Action is a small primary button.
- **At most three visible.** Collapsed: each older toast 14px higher, 5% smaller, and as tall as the front one. Expanded on hover or focus: full size with 14px gaps. Enter: the newest rises from 100% of its height below; others fade. Exit: fade (L40-43).
- Default life 5 s; loading never expires (`ui-sdk/components/toast/toaster.js` L29, L49). Time pauses while hovered, focused, swiped, or the window is inactive (`toast-api.js` L372-440).
- Swipe: axis chosen after 8px; dismisses past 40px, or past 8px at ≥.3 px/ms; resisted in other directions (`ui-sdk/components/toast/swipe.js` L3-40). F6 focuses the region. Escape on a focused toast closes only it.

### 10.2 Countdown toast (Undo send; L45-137, L180-199)

- A bar of fg/6 behind the content fills from left to right over the whole delay.
- In place of the icon: whole seconds left, mono 22/22 500 tabular, min-w 28, rolling down; at 0 a 24px spinner until the outcome arrives.
- Title becomes a caption (who it is for): 10.5px 600, uppercase, +.05em, muted-fg, one line. Description (the subject) is 500, one line.
- Bar and number follow the **real deadline**, not the toast's pausable timer.

### 10.3 Undo (`R/undo/undo-provider.tsx`, `docs/architecture/undo.md`)

- One level only; a new offer dismisses the last. 8 s, or the Undo send delay (L13, L142). `Mod+Z` or `Z` runs it, never in a text field.
- The toast appears with the action, before the server answers. Undo clears the offer first, so it cannot run twice, dismisses the toast, shows the "undone" toast at once, and turns that into the error if the inverse fails (L95-116).
- The server's answer amends the **same** toast while it is on offer, else makes a new one (L158-207): confirmed = no change; partial = error text, Undo kept, time restarted; failed = Undo withdrawn, error, optional action, optionally stays until dismissed; done = Undo and countdown removed, description kept.
- Which actions have Undo and what each reverses: `docs/architecture/undo.md`, "Actions with Undo".

---

## 11. Startup, closing, sign-in

- **Startup** (`C/startup/startup-splash.tsx`): full window, centred column max 320, gap 20: 32px tile with a spinner, "Waking Kisa", "Sorting the mail before anyone notices" (12/20). Failure: CircleAlert, "Startup failed", the message, outline "Retry". No fade between it and the app.
- **Closing** (`C/shell/app-closing-overlay.tsx` L28-46): the same layout over everything: "Tucking Kisa in" / "Saving your place before lights out". Appears at once.
- **Login screen**, with no accounts (`C/accounts/login-screen.tsx`): whole window drags. Column 384 wide, centred: app icon 40 radius 18.48 + "Kisa" 20 600 tight, gap 10; "Connect your mail" 16 500; "Gmail, iCloud and other accounts sign in with an app password."; optional note "Kisa starts fresh in this version" / "Add your accounts and set things up again."; full-width primary "Add account", h40.
- **Floating provider tiles**, only at window width ≥1024 (`C/accounts/floating-provider-icons.tsx`): 64px card tiles, radius 29.04, 1px ring border/60, shadow-md, logo 32. They fade in over 400ms, drift, and bounce off each other, the column (12 margin) and the window (16; 48 at the top). Hover scale 1.05, held 1.1, 150ms. A press under 4px "boops" the tile away and squashes the logo (rotate 0, −14, 10, 0; scale 1, .8, 1.12, 1; 450ms). Drag throws it at the pointer's speed over the last 80ms. Reduced motion: placed once and still. **Port `C/accounts/provider-tile-physics.ts` line for line**; it is pure code with no DOM.

### 11.1 Add account window (`R/account-setup/account-setup-app.tsx`)

- Body px 24 pb 16, pt 24 in a sheet or 8 under a strip; header 16 500 title + 12/19.5 muted-fg, mb 20; footer top border, px 24 py 12, lg buttons.
- **Step 1**, "Add account" / "Choose your mail provider." (L385-455): four outline buttons, gap 8, px 12 py 10, gap 12, 20px icon, name 14 500 + description, chevron: Gmail "Gmail and Google Workspace"; Apple "iCloud Mail"; Outlook "Outlook.com, Hotmail and Microsoft 365"; Other "Any other provider with IMAP". Without a Microsoft client: disabled, "This build of Kisa can’t sign in to Microsoft accounts."
- **Step 2** (L634-797): Name ("Optional. The name people see on mail you send."), Email address, then a password field with a reveal button and a link to create one, or nothing for Microsoft, or IMAP and SMTP server blocks (Server, Port 96px wide, Security: SSL/TLS or STARTTLS) for Other. Titles, descriptions and hints: L92-156.
- Buttons: Back (left, ghost), Cancel, "Sign in" / "Sign in with Microsoft"; pending "Signing in…" / "Waiting for Microsoft…" with a spinner. Fields turn read-only, not disabled, so focus stays.
- Errors show only after the first submit, one line in destructive, and focus moves to the field (L597-611). All messages: `R/account-setup/account-setup-form.ts` L160-311. Changing the port's security changes a default port.
- Cancel during a Microsoft sign-in stops only that sign-in (L773-782). Escape closes the window.
- **Sign in again**: address read-only, no name, servers or Back; description says Kisa keeps the mail (L482-487).
- **The password never enters shared state, logs or errors**: today it is read from the field once, on submit (L623), and kept only in the sealed credential. The port must keep that rule although there is no longer a process boundary (§13).

---

## 12. What is remembered, and where

| Key | Value | Source |
| --- | --- | --- |
| `kisa.sidebar.open`, `.width`, `.expandedScopes`, `.expandedLabelScopes`, `.favoriteLabels` | bool, px, address lists, `{accountId,label}` list | `SB/sidebar-preferences.ts` L11-15 |
| `kisa.mailbox.unreadOnly` | bool | `R/state/unread-filter-preference.ts` L7 |
| `kisa.shortcuts.v1` | changed shortcuts per platform | `R/hotkeys/preferences.ts` |
| `vite-ui-theme` | dark, light, system | `C/shell/theme-provider.tsx` |
| app settings file | §8.3 defaults | `shared/ipc/app.ts` L49-55 |
| window state files | bounds, maximised | `M/window/window-state.ts` L32-48 |

Unreadable values fall back to defaults. Entries of disconnected accounts are dropped on write.

---

## 13. Mapping to Rune

**Rule: use Rune's behaviour crates (`rune-headless`) and Kisa's own skins. Do not use `rune-kit` looks.**

| Need | Rune | Note |
| --- | --- | --- |
| easeInOut | `Easing::EASE_IN_OUT` = cubic(.42,0,.58,1) (`RUNE/crates/rune-motion/src/easing.rs` L30) | exact |
| Tailwind default, ease-out | `Easing::cubic(0.4,0.0,0.2,1.0)`, `Easing::cubic(0.0,0.0,0.2,1.0)` (L41) | `Easing::EASE_OUT` is (0,0,.58,1), **not** Tailwind's |
| Timed tween | `Curve::tween(duration: f32, easing: Easing) -> Curve`, seconds (`curve.rs` L24) |  |
| CSS transition that reverses midway | `Curve::tween_proportional(duration: f32, easing: Easing) -> Anim` (`curve.rs` L35) | use for hovers, chevrons, disclosure, dialogs |
| Enter and exit | `.transition(Transition)` + `.transition_motion(enter: impl Into<Anim>, exit: impl Into<Anim>)` (`RUNE/crates/rune-el/src/el/motion.rs` L461 on) |  |
| Titlebar | `Titlebar::new(42.0).traffic_lights(18.0, 14.0)` (`RUNE/crates/rune-el/src/window/titlebar.rs`); insets from `Cx::chrome_insets(&self) -> ChromeInsets` (`leading`, `trailing`) | X11 and some Wayland desktops need `.own_frame(true)` |
| Caption symbols | `Cx::caption_color(&mut self, color: Color)` (`runtime/cx/window.rs` L746) |  |
| Drag regions | `El::window_drag`, `El::no_window_drag` (`el/layout/pointer.rs` L44, L76) |  |
| Backdrop blur 4 | `El::backdrop_blur(impl Into<BackdropBlur>)` (`el/backdrop.rs` L261) | sigma = CSS px |
| Edge fade | `ScrollFade::feather(40.0)` or `.linear().full_at(96.0)` (`el/scroll/fade.rs` L85-129) | neither is exact, see gaps |
| Conic AI border | `El::conic_gradient(center: [f32; 2], from_angle: f32, stops)` (`el/visuals/paint.rs` L181) |  |
| Rolling digits | `RUNE/examples/odometer` | match NumberFlow timing |
| Undo Rune's defaults | see below |  |
| Shared state across windows | `AppHandle::open_shared_window(&self, spec: SharedWindowSpec<S>) -> WindowHandle` (`rune-host/src/app/handle.rs` L339), `Tx::open_shared_window` | thread windows see one mailbox state |
| Background, quit | `App::keep_running`, `App::on_close_request`, `App::on_quit_cleanup`, `App::keep_visible_during_quit_cleanup(bool)` (`app/quit_request.rs` L202-222) | the last shows the closing overlay |
| Dock hide | `NSApplication::set_activation_policy(&self, policy) -> bool` (`rune-objc/src/app_kit/app.rs` L43) |  |
| Badge, progress | `Taskbar`, `set_badge(Option<AppBadge>)` (`rune-shell/src/taskbar.rs` L129) | no progress on the macOS Dock |

Rune behaviours that would change Kisa's look unless turned off:

1. **Every element fades by default** when mounted or removed after the first frame: 0.3 s in, 0.24 s out (`el/motion.rs`, doc of `transition`). Kisa pops most content in at once: set `Transition::none()` or commit with `Tx::instant` wherever §2 lists nothing.
2. **Motion plays only in commits caused by input in that window.** Toasts, download progress and sidebar changes caused by the engine would land without animating. Call `Tx::animated` for those.
3. Layout motion and gradient colour changes are springs by default. Use the timed curves of §2.
4. `App::modal` and `App::transient_for` are ignored on macOS and Windows (`rune-host/src/window/spec/transient.rs` L193-232).

---

## 14. Gaps

| # | Gap | Severity | Proposal |
| --- | --- | --- | --- |
| 1 | Signature preview needs HTML rendering, and Freeform needs a rich text editor; Rune has no web view | blocker, shared with reader and composer | Reuse the port's HTML renderer and composer editor; ship Card mode first and preview it with native elements |
| 2 | One process: the password field's isolation is gone | major | Rune secure field; take the text once on submit into a zeroizing type; seal at once; never in app state, logs, `Debug` or undo history; test it |
| 3 | Add account as a macOS sheet: Rune has no sheet for app windows, and `modal` does nothing on macOS and Windows | major | Call `beginSheet` through `rune-objc`; on Windows disable the parent (`EnableWindow`). Fallback: an in-window dialog of 440x600 |
| 4 | Rune's default fades, input-only motion and springs (§13) | major | One Kisa motion module; no direct use of Rune's defaults; review each row of §2 |
| 5 | Scroll fade: Kisa grows the fade's **size** over 96px; Rune's `feather` grows 1:1, `full_at` grows its strength | minor | Start with `.linear().full_at(96)`; if visible side by side, drive `mask_linear` from the scroll offset |
| 6 | Linux: no native popup or application menus | major on Linux | Draw context menus with Kisa's menu; keep zoom and full screen as shortcuts |
| 7 | Reduced motion: Kisa separates the app setting from the OS one (§2.1); Rune has one switch | minor | Setting off: `Cx::reduced_motion(true)` and zero-duration curves, spinners still. OS only: keep the short fades |
| 8 | No macOS Dock progress | minor | Draw into `NSDockTile` through objc, or drop it; the titlebar ring already shows it |
| 9 | Screen eyedropper: only the icon exists | minor | `NSColorSampler` on macOS; hide the button elsewhere |
| 10 | Settings kept in Chromium's local storage are not readable by the port | minor | Fresh preferences file; do not parse Electron's storage. The user sets theme, shortcuts and favorites again |
| 11 | Versions line names Electron, Chromium, Node | minor, needs a decision | Show Kisa, Rune and engine versions |
| 12 | Updates: other feed and signing | major, owned elsewhere | Keep the state names of §6.7 as the contract |
| 13 | Caption symbols invisible in light mode today | minor | Fix, do not copy |
| 14 | Not verified on screen: traffic light inset width, real scrollbar width, dark outline-button hover, P3 destructive, NumberFlow timing | minor | Capture the demo build (`bun run --cwd apps/desktop dev:demo`) in both themes and compare before sign-off |
