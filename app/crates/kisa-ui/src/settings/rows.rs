//! What several pages build their rows from.

use super::target::{Setting, findable, is_lit};
use crate::ui::Ui;
use kisa_kit::Look;
use kisa_kit::spinner::spinner;
use kisa_kit::ui::button::{Button, Size};
use kisa_kit::ui::input::{Input, field_box};
use kisa_kit::ui::settings::SettingsRow;
use kisa_kit::ui::surface::dimmed;
use kisa_kit::ui::switch::Switch;
use rune::{El, Icon, InputBudget, Tx, row};

/// Builds a row that the search can lead to.
pub(super) fn build(ui: &Ui, look: Look, setting: Setting, settings_row: SettingsRow) -> El {
    findable(
        ui,
        setting,
        settings_row.highlighted(is_lit(ui, setting)).build(look),
    )
}

/// A row with a switch, which is named after it.
pub(super) fn switch(
    ui: &Ui,
    look: Look,
    setting: Setting,
    (title, description): (&str, &str),
    switch: impl FnOnce(String) -> Switch,
) -> El {
    build(
        ui,
        look,
        setting,
        SettingsRow::new(look, title)
            .description(look, description)
            .action(switch(format!("{}-switch", setting.key())).build(look)),
    )
}

/// A handler that needs nothing but the state.
pub(super) fn quiet(run: impl Fn(&mut Ui) + 'static) -> impl Fn(&mut Ui, &mut Tx) + 'static {
    move |ui, _| run(ui)
}

/// Pushes an element of a row to the row's end.
pub(super) fn at_end(el: El) -> El {
    row()
        .grow(1.0)
        .min_w(0.0)
        .items_center()
        .justify_end()
        .child(el)
}

/// The room beside the label of a button here, with an icon or without.
pub(super) const BUTTON_SIDE: f32 = 8.0;

/// The button's icon, or a spinner while it is at work.
pub(super) fn busy_icon(look: Look, button: Button, art: &'static Icon, is_busy: bool) -> Button {
    let button = button.px(BUTTON_SIDE);
    if is_busy {
        button.start(spinner(look, Size::Default.icon()).color(look.theme.foreground))
    } else {
        button.icon(art)
    }
}

/// How a text field looks beyond its input.
#[derive(Clone, Copy, Default)]
pub(super) struct FieldLook {
    /// UTF-16 units, as the engine counts them.
    pub max: usize,
    pub invalid: bool,
    pub disabled: bool,
    /// The least and the greatest height of one with several lines.
    pub area: Option<(f32, f32)>,
}

/// A text field that takes no more than the engine does.
pub(super) fn field(look: Look, input: Input, field: FieldLook) -> El {
    let FieldLook {
        max,
        invalid,
        disabled,
        area,
    } = field;
    let input = input.invalid(invalid).disabled(disabled);
    let input = if area.is_some() { input.area() } else { input };
    let editor = input.bare(look).input_budget(InputBudget::utf16_user(max));
    let shell = field_box(look, invalid).w_full().min_w(0.0).px(9.0);
    let shell = match area {
        None => shell.h(28.0).items_center().child(editor),
        Some((least, greatest)) => shell
            .min_h(least)
            .py(9.0)
            .items_start()
            .child(editor.w_full().max_h(greatest - 18.0)),
    };
    dimmed(look, shell, disabled)
}
