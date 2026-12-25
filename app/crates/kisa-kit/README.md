# kisa-kit

The look every Kisa screen uses: tokens, fonts, text styles, icons, motion, and
the root of a window. Read this before you draw anything. It holds what was
measured, and the traps that were found measuring it.

```rust
fn view(state: &State, cx: &mut Cx<State>) -> El {
    let look = Look::read(cx, state.scheme, state.animations);
    let mut overlays = Vec::new();
    // … rune_headless builders push popups and dialogs into `overlays`
    window_root(cx, look, base, overlays)
}
```

Pass `Look` by value. It contains the theme, motion curves, window size in
points, selection colour and a flag for widths of at least 768 points (`md`).
Use `fonts::with_fonts(spec)` and `font_smoothing(fonts::MAIN_SMOOTHING)` for the
main window. Setup and preview windows use `FontSmoothing::On`.

| Module | What is in it |
| --- | --- |
| `theme` | Light and dark colours. `pct(c, 0.4)` scales the existing alpha. `Color::alpha` replaces it, which breaks translucent colours such as dark `border` and `input` |
| `paint` | `radius::*`, `shadow::*`, `shadows()`, `hairline()` (`ring-1 ring-foreground/10`) |
| `font` | `XS`, `XS_RELAXED`, `LIST`, `SM`, …, `medium()`, `semibold()`, `tight()`, `tabular()`, `sized(px, leading)` |
| `icons` | `icons::lucide::*`, `icons::stroke(icon, size, 1.65)`, provider marks |
| `motion` | `Motion` and its curves, `secs::*`, `press_scale`, `pulse` |
| `island`, `popup`, `collapse`, `glide` | Things that move |
| `scroll_fade` | `scroll-fade-y`, `scroll-fade-x` |
| `spinner`, `window` | The spinner; `window_root` and the tooltip's look |
| `ui` | The components, one file each; see [Components](#components) |

## The one rule of motion

Rune animates everything unless told not to. Kisa animates almost nothing. So
`window_root` turns all of it off, and what moves says so, in two halves:

```rust
island(
    shell.offset(x, 0.0).offset_motion(curve), // animated_changes
    content,                                   // instant_changes + mount_whole
)
```

- **Shell and content are two elements.** `instant_changes` beats
  `animated_changes` on the same element, silently.
- **State-driven motion needs the shell.** `offset`, `scale`, `rotate` and
  `opacity` with their `*_motion` jump on a plain element, even though the
  curve is right there. `animated_width` and `animated_height_auto` are the
  exception, but use `collapsible_*` anyway.
- **An animated size can be forgotten.** Rune starts `animated_width` and
  `animated_height` with the next frame, and drops the move when the view is
  built again before that, as an `on_mount` in the same change makes it. The
  element then stays at its old size. Keep a `collapse::Widths` in the state
  where that can happen.
- **What is there only at times opens its room.** `collapse::unfold` is the
  place of a row, a strip or a notice that comes and goes: the room opens and
  closes while the content fades. The place is always built, with or without
  content. A web view cannot fade; the reader's `message::fold` only cuts it.
- **Hover and press need no shell.** `hover_fill(c).hover_motion(a, b)` works
  anywhere. Without `hover_motion` a hover is instant.
- **A fill that follows state is instant**, in a shell or not, because the root
  sets `motion(Spring::NONE)`. To ease one, keep a `Live<Color>` in the state
  and use `.live_fill(live.smooth_with(curve))`. It blends in OKLab.

Nothing in Kisa springs, overshoots or staggers. Take curves from
[`look.motion`](src/motion.rs), never from Rune. A transition reverses in
proportion to how far it travelled. A tween restarts from the current value
and takes its full duration.

| Behavior | Helper |
| --- | --- |
| Standard transition | `css_transition(secs)` |
| Transition with a specific easing curve | `css_ease(secs, TW_OUT)` |
| Transition that respects reduced motion | `css_safe(secs, TW)` |
| Full-duration ease-in-out tween | `motion_tween(secs)` |

Three modes come from two switches. Do not test for them in views: the curves
become instant by themselves.

| Mode | Standard transitions | `css_safe`, `motion_tween` | Spinner |
| --- | --- | --- | --- |
| Full | runs | runs | turns |
| System reduced motion | **runs** | instant | turns (`spin_safe` does not) |
| Animations off in Kisa | instant | instant | still |

## Components

One module of `kisa_kit::ui` each. The rules they share:

- A component is a builder that ends in `.build(look)` and gives an `El`. A
  caller keeps the state in its own struct and hands in the lens to it,
  `|s: &mut State| &mut s.menu`.
- What opens is pushed into `layer`, the `Vec<El>` that goes to `window_root`.
  What `build` returns is the trigger, for the layout.
- **Keys are global.** The button that opens `Menu::new("labels")` has the key
  `labels-trigger`, a popover's too; a field's key is its editor's, so
  `tx.focus("subject", false)` puts the caret in it.
- To change a field's text yourself use `put_text(&mut s.subject, "…")`. A new
  `TextEdit` in its place drops the focus.
- Menus, selects, popovers and calendars take the press outside that closes
  them; it does not reach what is under it.

In the examples `state` is the view's state, `s` the same one in a handler.

**Buttons.** `Variant::{Default, Outline, Secondary, Ghost, Destructive, Ai,
Link}`, `Size::{Xs, Sm, Default, Lg, IconXs, IconSm, Icon, IconLg}`. `expanded`
is for what folds open below it, with `collapsible_height`.
`working` makes the light around an `Ai` button quicker and brighter while AI is at it.

```rust
Button::new("send")
    .label("Send")
    .icon(&SEND)
    .on_press(|s: &mut State| s.sent += 1)
    .build(look)
```

```rust
Button::icon_only("reply", "Reply", &REPLY)
    .variant(Variant::Ghost)
    .build(look)
    .help("Reply")
    .help_keys(["R"])
```

```rust
ButtonGroup::new()
    .button(Button::new("send").label("Send"))
    .separator()
    .button(Button::icon_only("later", "Send later", &CHEVRON_DOWN))
    .build(look)
```

**Tooltips** are `El::help`, as above; `window_root` gives them their look.

**Choices.** `Radio` goes in a `radio_group(name)`, `Toggle` in a
`toggle_group(name)`.

```rust
Checkbox::new("pick", "Select thread", state.on)
    .on_toggle(|s: &mut State, _| s.on = !s.on)
    .build(look)
```

```rust
Switch::new("read", "Mark as read on open", state.on)
    .on_toggle(|s: &mut State, _| s.on = !s.on)
    .build(look)
```

```rust
Toggle::new("bold", "Bold", state.on)
    .icon(&BOLD)
    .on_toggle(|s: &mut State, _| s.on = !s.on)
    .build(look)
```

**Field menus.** `Input` and `SecretField` extend Rune's menu with Undo, Redo,
Paste and Match Style, Delete and Select All. Use `field_menu::field_menu` for
a custom editor. Menu items invoke the same actions as the keyboard.

**Fields.** `area()` makes many lines. `SecretField` is for passwords: its text
never reaches the accessibility tree, the undo stack or `Debug`.

```rust
Field::new(
    Input::new("name", &state.text)
        .name("Name")
        .on_edit(|s: &mut State| &mut s.text)
        .build(look),
)
.label("Name")
.error(state.error.clone())
.build(look)
```

```rust
SecretField::new("password", "App password", &state.secret)
    .on_edit(|s: &mut State| &mut s.secret)
    .on_submit(|s: &mut State, _| s.sent += 1)
    .build(look)
```

```rust
InputGroup::new(
    Input::new("search", &state.text)
        .name("Search")
        .on_edit(|s: &mut State| &mut s.text),
)
.start_icon(look, &SEARCH)
.end_tight(kbd_in_field(look, "/"))
.build(look)
```

**Select** opens with the chosen row over the trigger.

```rust
Select::new("font", "Font")
    .option("geist", "Geist")
    .option("serif", "Serif")
    .current(Some(state.id.clone()))
    .width(160.0)
    .build(
        look,
        &state.select,
        |s: &mut State| &mut s.select,
        |s: &mut State, id: &str, _| s.id = id.to_owned(),
        layer,
    )
```

**Menus.** `check` and `radio` rows, `submenu`, `group`, `separator`. `closes(false)`
keeps the menu open after a choice. The menu for a right click on text is the
system's and comes with every field; there is no component for it.

```rust
Menu::new("labels")
    .label("Labels")
    .item(
        MenuItem::check("work", "Work", state.on)
            .closes(false)
            .on_select(|s: &mut State, _| s.on = !s.on),
    )
    .separator()
    .item(MenuItem::new("new", "New label").icon(&PLUS))
    .build(
        look,
        Button::icon_only("labels", "Labels", &TAG).variant(Variant::Ghost),
        &state.menu,
        |s: &mut State| &mut s.menu,
        layer,
    )
```

**Popover.**

```rust
Popover::new("about", "About labels")
    .child(popover_title(look, "About labels"))
    .child(popover_description(look, "A label belongs to one account."))
    .build(
        look,
        Button::new("about").label("About"),
        state.on,
        |s: &mut State| &mut s.on,
        layer,
    )
```

**Dialogs.** `Dialog::alert` closes by its buttons and Escape only. A question is
asked from a handler and answered in a callback; more than one queue up.

```rust
Dialog::new("rename", "Rename label")
    .description("It changes on every thread.")
    .footer([Button::new("save").label("Save").build(look)])
    .build(
        look,
        state.on,
        |s: &mut State, _: &mut Tx| s.on = false,
        layer,
    )
```

```rust
Button::new("disconnect")
    .label("Disconnect")
    .on_press(|s: &mut State| {
        s.confirms.ask(
            Question::new("Disconnect account?")
                .confirm_label("Disconnect")
                .destructive()
                .on_answer(|s: &mut State, yes, _| s.on = yes),
        )
    })
    .build(look)
```

```rust
state.confirms.build(
    look,
    |s: &mut State| &mut s.confirms,
    |s: &mut State| &mut s.toasts,
    layer,
)
```

**Toasts.** The app calls `Toasts::poll` from its `poll`, `window_focus` when the
window's focus changes and `focus` for F6, before Rune sees the key
(`App::on_key_capture`). Time stands still while the pointer, the keyboard focus
or a drag is on the stack and while the window is in the background; a
countdown goes on. What a countdown shows is not what sends the mail: undo
belongs to the send queue.

```rust
Button::new("send")
    .label("Send")
    .on_press(|s: &mut State, tx: &mut Tx| {
        s.toasts.show(
            tx,
            Toast::new(ToastKind::Default, "Sending email")
                .description("Offer")
                .action("Undo", |s: &mut State, _| s.sent = 0)
                .countdown(Duration::from_secs(10)),
        );
    })
    .build(look)
```

```rust
state
    .toasts
    .build(look, |s: &mut State| &mut s.toasts, layer)
```

**Tabs** give the row of tabs and the panel. `vertical()` for the settings.

```rust
Tabs::new("settings", "Settings", state.id.clone())
    .tab(Tab::new("general", "General").icon(&SETTINGS_2))
    .tab(Tab::new("data", "Data"))
    .build(look, el(), |s: &mut State, id: &str, _| {
        s.id = id.to_owned()
    })
```

**Lists to choose from.** `Command` is a field over its list; the caller filters
the picks by `state.command.query`. `Combobox` holds values as pills with
suggestions. `TriggerMenu` lists at the caret of an editor: give its `on_key` to
the editor. All take [`Pick`]s.

```rust
Command::new("palette", "Commands")
    .placeholder("Search mail")
    .empty("Nothing found")
    .picks([Pick::new("archive", "Archive").on_choose(|s: &mut State, _| s.sent += 1)])
    .build(look, &state.command, |s: &mut State| &mut s.command)
```

```rust
Combobox::new("to", "To")
    .values(state.to.clone())
    .suggestions([Pick::new("lena@example.com", "lena@example.com")])
    .on_choose(|s: &mut State, id: &str, _| {
        s.to.push(id.to_owned());
        s.people.clear();
    })
    .on_remove(|s: &mut State, id: &str, _| s.to.retain(|to| to != id))
    .on_query(|s: &mut State, _| s.people.open())
    .build(look, &state.people, |s: &mut State| &mut s.people, layer)
```

```rust
TriggerMenu::new("slash", "Templates")
    .picks([Pick::new("notes", "Meeting notes").on_choose(|s: &mut State, _| s.on = false)])
    .build(
        look,
        &state.lit,
        |s: &mut State| &mut s.lit,
        [40.0, 40.0, 1.0, 20.0],
        layer,
    )
```

**Date and time.** `DateState` reads a typed date in the system's order. While
`is_refused()` the text is no date and `value()` is still the one before: do not
send then. Pass `DateLabels` in the system's language, or it is English.

```rust
DatePicker::new("date", "Date", state.today)
    .min(state.today)
    .focus_next(TimeInput::<State>::first_segment("time"))
    .build(look, &state.date, |s: &mut State| &mut s.date, layer)
```

```rust
TimeInput::new("time", "Time", HourCycle::H24)
    .build(look, &state.time, |s: &mut State| &mut s.time)
```

**Colour.** `swatch` is the dot beside it.

```rust
color_panel(
    look,
    "label-color",
    &state.color,
    |s: &mut State| &mut s.color,
    |s: &mut State, hex, _| s.id = hex,
)
```

**Scrolling.** `lines` is the scroller's key; `scroll_fade_y` goes on before the
bar.

```rust
scroll_area(
    look,
    "lines",
    &state.bar,
    BarLook::Overlay,
    col()
        .key("lines")
        .scroll(ScrollSpec::default())
        .child(el().h(900.0)),
)
.h(120.0)
```

**Moving things.** The splitter is the last child of the pane it resizes. A row
of the sortable list wires its own button; arrows move it after Space.

```rust
Splitter::new("sidebar-edge", "Resize sidebar", state.width, 240.0)
    .range(200.0, 400.0)
    .on_change(|s: &mut State, width, _| s.width = width)
    .build(look, &state.splitter, |s: &mut State| &mut s.splitter)
```

```rust
SortableList::new("accounts", "Accounts")
    .row("maya", "Maya", move |handle| {
        handle.wire(Button::icon_only("grip", "Move Maya", &GRIP_VERTICAL).build(look))
    })
    .build(
        look,
        &state.sort,
        |s: &mut State| &mut s.sort,
        |s: &mut State, order, _| s.to = order,
    )
```

**Small ones.**

```rust
badge(look, BadgeVariant::Secondary, Some(&CHECK), "Connected")
```

```rust
count(look, "128")
```

```rust
kbd_group(look, ["⌘", "Enter"])
```

```rust
row()
    .child(separator(look))
    .child(vertical_separator(look))
    .child(skeleton(look, radius::MD).w(160.0).h(16.0))
    .child(avatar(look, "M", 24.0))
```

```rust
Alert::new("Sign in again")
    .icon(&TRIANGLE_ALERT)
    .description("The server refused the password.")
    .destructive()
    .build(look)
```

```rust
Empty::new("Nothing here yet")
    .icon(&INBOX)
    .description("Mail that you archive stays searchable.")
    .build(look)
```

```rust
ProgressBar::new("Indexing", Some(0.4), 160.0).build(look)
```

```rust
toolbar(
    "Format",
    [
        Button::icon_only("bold", "Bold", &BOLD).build(look),
        toolbar_separator(look),
    ],
)
```

```rust
breadcrumb(
    look,
    [crumb(look, "Settings", false), crumb(look, "General", true)],
)
```

```rust
Item::new("offer.pdf")
    .description("184 KB")
    .icon(&FILE_TEXT)
    .variant(ItemVariant::Outline)
    .build(look)
```

```rust
settings_section(
    look,
    "Reading",
    None,
    settings_rows(
        look,
        [SettingsRow::new(look, "Mark as read on open")
            .action(Switch::new("read", "Mark as read on open", state.on).build(look))
            .build(look)],
    ),
)
```

## Traps

**A change with no input behind it does not animate.** Sync, timers, an undo
running out: Rune lands such a commit at once. Rows jump, removed ones are cut,
popups appear whole. The handler has to ask:

```rust
fn poll(state: &mut State, _: f64, tx: &mut Tx) -> bool {
    if state.apply_sync() {
        tx.animated();
    }
    …
}
```

This rule only holds in a host. `Runtime::new` in a test animates regardless;
use `App::new(spec).headless_runtime(size, Env::new(dark, 2.0))`. The
`collapsible_*` helpers travel either way, so pass `Anim::INSTANT` when a change
of size should not be seen (a resize, a restored setting).

**The first child of a shell fades in on its own.** With animations off, an
instant shell still showed its content fading for 0.3 s: Rune's default
entrance. `island`, `presence`, `popup_shell`, `collapsible_*` and
`dialog_panel` deal with it through `island::still`. If you write
`animated_changes()` yourself, wrap what is inside in `still()`.

**A new list fades in, row by row.** `glide_stack` mounts its first rows whole.
Give it a new key for a new mailbox or search, or the old list's rows will
glide to the new list's places.

**A dialog's motion goes on its layer, not its panel.** `rune_headless::Dialog`
wraps the panel in a window-sized layer and removes both together, so an exit on
the panel is cut. The layer is centred on the panel, so scaling it is the same:

```rust
rune_headless::Dialog::new("settings")
    .open(state.open)
    .scrim(dialog_backdrop(look))
    .layer_box(dialog_layer(look))
    .content(dialog_panel(panel))
    .on_close(|s: &mut State| s.open = false)
    .build(&mut overlays);
```

This holds only while the panel is in the middle. One placed elsewhere needs
`Transition::scale_anchor` with the panel's centre as a share of the window.

**`rune_headless::root` adds an outer element** and puts the overlays beside the
base, not inside it. Rules set on the base do not reach them. `window_root` sets
its rules on the outer one; do not call `rune_headless::root` yourself.

**Rows are drawn where layout does not know them.** `glide_row` lays every row
at (0, 0) and draws it at `top`. Clicks, `presented()` and visibility follow the
drawn place (row 28 of 30 was checked after scrolling to it), but
`Tx::scroll_to` and the like cannot be trusted: compute the offset from the same
`top`s.

**A press reaches the state in the next frame**, not in `pointer_up`. In a test,
run a frame before you assert.

**Line height.** Use the styles in [`font`](src/font.rs) so that labels,
fields and lists keep their intended line heights.

**Icons.** Use the default stroke width of 2 unless matching a shell or
sidebar control with a narrower stroke.

## Measured

`cargo run -p kisa-kit --example motion_report`, with frames of
1/120 s. It exits with 1 if anything is off.

Against the exact curves, the worst frame:

| | Error |
| --- | --- |
| Sidebar 264 to 0 and back, 200 ms ease-in-out | 0.004 pt |
| Panel to its content's height (138), 150 ms | 0.004 pt |
| Popup .95 to 1 and fade, 100 ms | under 0.0001 |
| Row glides 240 ms, removed row fades 160 ms, from input and from a sync | 0.004 pt, 0.0002 |
| Reversed half way: popup, panel, sidebar, glide, row fade | 0.004 pt, 0.002 |
| Press, `shown`, offset, scale, turn, `entrance`, `live_fill` | 0.009 pt |

A leaving element disappears once it is under 1/255, one frame early at most.

`cargo run -p kisa-kit --example text_widths` checks text widths and line
wrapping against the reference values in [the example](examples/text_widths.rs).

## Working on the kit

- `cargo run -p kisa-kit --example gallery` shows everything. Add a file to
  `examples/gallery/`, list it in `PAGES`, and give it a light and a dark scene.
  `-- --snap out.png --scene icons-dark --size 900x760 --scale 2 --settle`
  draws one without a window. `-- --snap out.png --scene popups-dark --at 1.2
  --script events.json --tree out.json` plays input first: `[{"t": 0.1, "type":
  "tap", "key": "labels-trigger"}, {"t": 0.4, "type": "key", "name": "Down"}]`.
  The tree has every role, name, focus and rectangle.
- To add an icon, copy the inside of its SVG from Lucide into
  `src/icons/lucide.rs`.
- Looks are checked by eye and by the two reports, not by `cargo test`: the
  repository keeps tests for what can lose, leak or misdirect mail.
- `assets/fonts/LICENSE-*.txt` and `src/icons/LICENSE-lucide.txt` must ship with
  the app.
