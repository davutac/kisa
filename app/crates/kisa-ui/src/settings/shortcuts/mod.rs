//! Shortcuts: every command with its keys, filtered by words, by keys or by group.

mod editor;

use super::frame::{page_side, scroller};
use super::rows::{BUTTON_SIDE, at_end, quiet};
use super::target::{Setting, is_lit, reached};
use super::{SCROLLER, state};
use crate::hotkeys::groups::{self, Filter, GROUPS, Group};
use crate::hotkeys::{self, Command, change_keymap, keys};
use crate::ui::Ui;
use crate::windows::MAIN;
use editor::Editor;
use kisa_kit::icons::lucide::{PENCIL, ROTATE_CCW, SEARCH, X};
use kisa_kit::island::still;
use kisa_kit::paint::radius;
use kisa_kit::scroll_fade::FadeSize;
use kisa_kit::theme::pct;
use kisa_kit::ui::button::{Button, Size, Variant};
use kisa_kit::ui::confirm::Question;
use kisa_kit::ui::input::{Input, put_text};
use kisa_kit::ui::input_group::{InputGroup, group_button};
use kisa_kit::ui::menu::{Entry, Menu, MenuItem, MenuState, MenuWidth, value_button};
use kisa_kit::ui::settings::{settings_rows, settings_section};
use kisa_kit::{Look, font, icons, motion};
use rune::{Align, El, Key, KeyEvent, TextEdit, Tx, col, el, row, text};

pub(super) const FILTER: &str = "settings-shortcut-filter";

pub(super) struct State {
    filter: TextEdit,
    view: Filter,
    menu: MenuState,
    editor: Option<Editor>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            filter: TextEdit::new(""),
            view: Filter::All,
            menu: MenuState::default(),
            editor: None,
        }
    }
}

impl State {
    pub fn is_editing(&self) -> bool {
        self.editor.is_some()
    }
}

fn shortcuts(ui: &mut Ui) -> &mut State {
    &mut state(ui).view.shortcuts
}

pub(super) fn page(ui: &Ui, look: Look, layer: &mut Vec<El>) -> El {
    let state = &ui.main().settings.view.shortcuts;
    let found = groups::find(&ui.keymap, &state.filter.text, state.view);
    let content = col()
        .items_stretch()
        .grow(1.0)
        .max_w(768.0)
        .min_w(0.0)
        .gap(24.0);
    let content = if found.is_empty() {
        content.child(nothing(ui, look))
    } else {
        content.children(
            found
                .iter()
                .map(|(group, commands)| section(ui, look, *group, commands)),
        )
    };
    let list = scroller(
        ui,
        look,
        [FadeSize::Points(8.0), FadeSize::Auto],
        col()
            .items_stretch()
            .px(page_side(look))
            .pt(8.0)
            .pb(48.0)
            .child(row().w_full().justify_center().child(content)),
    );
    if let Some(editor) = &state.editor {
        editor::dialog(ui, look, editor, layer);
    }
    let bar = bar(ui, look, &found, layer);
    col().child(bar).child(list)
}

// ---------------------------------------------------------------- The bar

fn bar(ui: &Ui, look: Look, found: &[(Group, Vec<Command>)], layer: &mut Vec<El>) -> El {
    let state = &ui.main().settings.view.shortcuts;
    let only_result = match found {
        [(_, commands)] if commands.len() == 1 => commands.first().copied(),
        _ => None,
    };
    let is_filtered = !state.filter.text.is_empty();
    let field = Input::new(FILTER, &state.filter)
        .name("Filter shortcuts")
        .placeholder("Search actions or keys")
        .font(font::sized(13.0, font::leading::SM))
        .on_edit(|ui: &mut Ui| &mut shortcuts(ui).filter)
        .on_change(|_: &mut Ui, tx: &mut Tx| tx.scroll_to_instant(SCROLLER, 0.0, 0.0))
        .on_key(move |ui: &mut Ui, event: &KeyEvent, tx: &mut Tx| {
            match (&event.key, only_result) {
                (Key::Escape, _) if !shortcuts(ui).filter.text.is_empty() => {
                    set_filter(ui, "", tx);
                    true
                }
                (Key::Enter, Some(command)) if !tx.key_repeat() => {
                    editor::open(ui, command, tx);
                    true
                }
                _ => false,
            }
        });
    let mut field = InputGroup::new(field)
        .start_icon(look, &SEARCH)
        .height(32.0);
    if is_filtered {
        field = field.end_tight(
            group_button(Button::icon_only(
                "settings-shortcut-clear",
                "Clear shortcut filter",
                &X,
            ))
            .size(Size::IconXs)
            .on_press(|ui: &mut Ui, tx: &mut Tx| {
                set_filter(ui, "", tx);
                tx.focus(FILTER, true);
            })
            .build(look),
        );
    }
    let mut bar = row()
        .items_center()
        .gap(8.0)
        .grow(1.0)
        .max_w(768.0)
        .min_w(0.0)
        .pt(20.0)
        .pb(12.0)
        .child(field.build(look).grow(1.0).min_w(0.0))
        .child(view_menu(ui, look, layer));
    if ui.keymap.has_changes() {
        bar = bar.child(
            Button::new("settings-shortcuts-reset")
                .label("Reset all")
                .variant(Variant::Ghost)
                .icon(&ROTATE_CCW)
                .px(BUTTON_SIDE)
                .on_press(quiet(ask_reset))
                .build(look),
        );
    }
    row().justify_center().px(page_side(look)).child(bar)
}

fn view_label(view: Filter) -> &'static str {
    match view {
        Filter::All => "All shortcuts",
        Filter::Custom => "Customized",
        Filter::Unassigned => "Unassigned",
        Filter::Only(group) => group.label(),
    }
}

fn view_menu(ui: &Ui, look: Look, layer: &mut Vec<El>) -> El {
    let state = &ui.main().settings.view.shortcuts;
    let item = |view: Filter| {
        let label = view_label(view);
        MenuItem::radio(label, label, view == state.view)
            .closes(true)
            .on_select(move |ui: &mut Ui, tx: &mut Tx| {
                shortcuts(ui).view = view;
                tx.scroll_to_instant(SCROLLER, 0.0, 0.0);
            })
    };
    let groups = GROUPS.map(|group| -> Entry<Ui> {
        item(Filter::Only(group))
            .end(at_end(
                text(group.commands().len().to_string())
                    .font(font::tabular(font::XS_RELAXED))
                    .color(look.theme.muted_foreground)
                    .a11y_hidden(),
            ))
            .into()
    });
    let label = view_label(state.view);
    Menu::new("settings-shortcut-view")
        .align(Align::End)
        .width(MenuWidth::Points(208.0))
        .item(item(Filter::All))
        .item(item(Filter::Custom))
        .item(item(Filter::Unassigned))
        .separator()
        .entries(groups)
        .build(
            look,
            value_button(look, format!("Show shortcuts, {label}"), label)
                .height(32.0)
                .gap(8.0),
            &state.menu,
            |ui: &mut Ui| &mut shortcuts(ui).menu,
            layer,
        )
        .max_w(160.0)
}

fn set_filter(ui: &mut Ui, filter: &str, tx: &mut Tx) {
    put_text(&mut shortcuts(ui).filter, filter);
    tx.scroll_to_instant(SCROLLER, 0.0, 0.0);
}

fn clear_filters(ui: &mut Ui, tx: &mut Tx) {
    set_filter(ui, "", tx);
    shortcuts(ui).view = Filter::All;
    tx.focus(FILTER, true);
}

fn ask_reset(ui: &mut Ui) {
    let question = Question::new("Restore all default shortcuts?")
        .description(
            "Your custom shortcuts will be removed and unassigned actions will get their original \
             keys back.",
        )
        .confirm_label("Restore defaults")
        .destructive()
        .on_answer(|ui: &mut Ui, yes, tx| {
            if yes {
                change_keymap(ui, hotkeys::Keymap::reset_all);
                clear_filters(ui, tx);
            }
        });
    ui.window_mut(MAIN).confirms.ask(question);
}

// ---------------------------------------------------------------- The list

fn nothing(ui: &Ui, look: Look) -> El {
    let view = ui.main().settings.view.shortcuts.view;
    let message = if view == Filter::Custom && !ui.keymap.has_changes() {
        "You’re using the default shortcuts."
    } else {
        "No shortcuts match your filters."
    };
    col()
        .items_center()
        .gap(12.0)
        .py(32.0)
        .child(
            text(message)
                .font(font::SM)
                .color(look.theme.muted_foreground)
                .role("status"),
        )
        .child(
            Button::new("settings-shortcuts-all")
                .label("Show all shortcuts")
                .variant(Variant::Secondary)
                .on_press(clear_filters)
                .build(look),
        )
}

fn section(ui: &Ui, look: Look, group: Group, commands: &[Command]) -> El {
    let last = commands.len().saturating_sub(1);
    let rows = commands.iter().enumerate().flat_map(|(at, command)| {
        let corner = |at_end: bool| {
            if at_end { radius::XL - 1.0 } else { 0.0 }
        };
        let (top, bottom) = (corner(at == 0), corner(at == last));
        let row = shortcut(ui, look, group, *command, [top, top, bottom, bottom]);
        let line = (at != last).then(|| el().h(1.0).fill(look.theme.border).inert());
        [
            Some(col().items_stretch().role("listitem").child(row)),
            line,
        ]
    });
    // These rows are lower than those of the other pages, so the card gets them as one.
    let list = settings_rows(look, [col().items_stretch().children(rows.flatten())]);
    if group != Group::Accounts {
        return settings_section(look, group.label(), None, list);
    }
    // Small, and in line with the title, unlike other sections' descriptions.
    let note = text("Numbers follow the sidebar order. Sender shortcuts apply to new emails.")
        .font(font::XS)
        .color(look.theme.muted_foreground)
        .wrap()
        .pl(20.0)
        .mt(-8.0);
    settings_section(
        look,
        group.label(),
        None,
        col().items_stretch().gap(12.0).child(note).child(list),
    )
}

fn shortcut(ui: &Ui, look: Look, group: Group, command: Command, corners: [f32; 4]) -> El {
    let theme = look.theme;
    let setting = Setting::Shortcut(command);
    let key = setting.key();
    let is_custom = ui.keymap.is_changed(command);
    let platform = ui.keymap.platform();
    let bindings = ui.keymap.keys(command);
    let spoken = if bindings.is_empty() {
        "Unassigned".to_owned()
    } else {
        let modifier = if platform.is_mac() {
            "Command"
        } else {
            "Control"
        };
        let spoken: Vec<String> = bindings
            .iter()
            .map(|binding| binding.replacen("Mod", modifier, 1))
            .collect();
        spoken.join(" or ")
    };
    let custom = if is_custom { "custom, " } else { "" };
    let name = format!(
        "Edit shortcut for {} in {}, {custom}{spoken}",
        command.label(),
        group.label(),
    );

    let curve = look.motion.css_transition(motion::secs::DEFAULT);
    let mut face = row()
        .key(key.clone())
        .w_full()
        .min_h(44.0)
        .items_center()
        .gap(8.0)
        .px(21.0)
        .py(9.0)
        .corners(corners)
        .focus_ring(2.0, -2.0, theme.ring)
        .hover_group_pointer()
        .hover_fill(pct(theme.muted, theme.pick(1.0, 0.5)))
        .hover_motion(curve, curve);
    if is_lit(ui, setting) {
        face = face.fill(theme.muted);
    }
    face = face.child(
        text(command.label())
            .font(font::SM)
            .color(theme.popover_foreground)
            .wrap()
            .shrink()
            .min_w(0.0),
    );
    if is_custom {
        face = face.child(text("Custom").font(font::XS).color(theme.muted_foreground));
    }
    let hints = bindings
        .iter()
        .map(|binding| keys::format(binding, platform));
    face = face
        .child(
            icons::stroke(&PENCIL, 12.0, 2.0)
                .color(theme.muted_foreground)
                .group_opacity(0.0, 1.0)
                .group_focus_within(key.clone())
                .a11y_hidden(),
        )
        .child(at_end(key_caps(look, hints, true)));
    let row = rune_headless::Button::new(still(face))
        .label(name)
        .on_press(move |ui: &mut Ui, tx: &mut Tx| editor::open(ui, command, tx))
        .build();
    if !is_lit(ui, setting) {
        return row;
    }
    row.on_focus_change(move |ui: &mut Ui, has_focus: bool, tx: &mut Tx| {
        reached(ui, setting, &key, has_focus, tx);
    })
}

/// A command's shortcuts, with "or" between them: the modifiers of one are pressed together.
fn key_caps(look: Look, hints: impl IntoIterator<Item = String>, at_end: bool) -> El {
    let theme = look.theme;
    let muted = |label: &str| {
        text(label.to_owned())
            .font(font::XS)
            .color(theme.muted_foreground)
    };
    let mut caps = row()
        .items_center()
        .flex_wrap()
        .gaps(4.0, 6.0)
        .min_w(0.0)
        .shrink();
    if at_end {
        caps = caps.justify_end();
    }
    let mut is_first = true;
    for hint in hints {
        let mut one = row().items_center().gap(6.0);
        if !std::mem::replace(&mut is_first, false) {
            one = one.child(muted("or"));
        }
        caps = caps.child(one.child(cap(look, hint)));
    }
    if is_first {
        caps = caps.child(muted("Unassigned"));
    }
    caps
}

fn cap(look: Look, hint: String) -> El {
    let theme = look.theme;
    row()
        .h(22.0)
        .min_w(24.0)
        .px(7.0)
        .items_center()
        .justify_center()
        .radius(radius::MD)
        .fill(theme.muted)
        .border(1.0, theme.border)
        .child(
            text(hint)
                .font(font::medium(font::XS))
                .color(theme.foreground),
        )
}
