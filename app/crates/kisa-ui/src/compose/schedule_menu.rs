//! The menu of times beside Send, and the dialog for a time of the user's own.

use super::schedule::{self, Custom, Delivery};
use super::{date_names, send};
use crate::hotkeys::{self, Command};
use crate::ui::Ui;
use kisa_kit::icons::lucide::CALENDAR_CLOCK;
use kisa_kit::ui::button::{Button, Size, Variant};
use kisa_kit::ui::date_picker::DatePicker;
use kisa_kit::ui::dialog::Dialog;
use kisa_kit::ui::field::{Field, field_error};
use kisa_kit::ui::menu::{Menu, MenuItem, MenuWidth};
use kisa_kit::ui::time_input::TimeInput;
use kisa_kit::{Look, font};
use kisa_shared::schedule::{SchedulePreset, time_zone_name};
use rune::{Align, El, LiveRegion, Side, Tx, col, row, text};

const TIME: &str = schedule::TIME_KEY;

fn delivery(ui: &mut Ui) -> &mut Delivery {
    &mut ui.main_mut().compose.delivery
}

pub(super) fn view(ui: &Ui, look: Look, is_busy: bool, layer: &mut Vec<El>) -> El {
    let state = &ui.main().compose.delivery;
    let dates = ui.clock.dates();
    let is_disabled = is_busy || !send::can_send(ui, false);
    let (label, hint) = match state.picked {
        None => {
            let label = "Schedule send".to_owned();
            let hint = hotkeys::title(ui, Command::ComposerSchedule, &label);
            (label, hint)
        }
        Some(at) => {
            let label = format!("Selected send time: {}", dates.date_time(at));
            (label.clone(), label)
        }
    };
    let corner = Size::Icon.radius();
    let trigger = Button::icon_only("compose-schedule", label, &CALENDAR_CLOCK)
        .variant(Variant::Secondary)
        .corners([0.0, corner, corner, 0.0])
        .disabled(is_disabled);
    let now = ui.clock.now();
    let presets = SchedulePreset::ALL.iter().map(|preset| {
        let at = preset.scheduled_at(now, dates.time_zone());
        let line = |words: String| text(words).font(font::XS_RELAXED);
        let theme = look.theme;
        let lines = col()
            .child(line(preset.label().to_owned()).color(theme.popover_foreground))
            .child(line(dates.date_time(at)).color(theme.muted_foreground));
        // A menu's row has one line of its own, so both are part of what stands before it.
        MenuItem::new(preset.label(), "")
            .name(format!("{} {}", preset.label(), dates.date_time(at)))
            .start(lines)
            .on_select(move |ui: &mut Ui, tx| schedule::pick(ui, at, tx))
    });
    let custom = MenuItem::new("custom", "Pick date & time")
        .icon(&CALENDAR_CLOCK)
        .on_select(|ui: &mut Ui, tx| schedule::open_custom(ui, tx));
    let trigger = Menu::new("compose-schedule")
        .side(Side::Top)
        .align(Align::End)
        .width(MenuWidth::Points(256.0))
        .group("Schedule send", presets)
        .separator()
        .item(custom)
        .build(
            look,
            trigger,
            &state.menu,
            |ui: &mut Ui| &mut delivery(ui).menu,
            layer,
        )
        .help(hint);
    dialog(ui, look, layer);
    trigger
}

fn dialog(ui: &Ui, look: Look, layer: &mut Vec<El>) {
    let custom = &ui.main().compose.delivery.custom;
    if !custom.is_open {
        return;
    }
    let dates = ui.clock.dates();
    let zone = time_zone_name(dates.time_zone());
    let cancel = Button::new("compose-time-cancel")
        .label("Cancel")
        .variant(Variant::Secondary)
        .on_press(|ui: &mut Ui, tx: &mut Tx| schedule::close_custom(ui, tx))
        .build(look);
    let take = Button::new("compose-time-take")
        .label("Use this time")
        .px(8.0)
        .icon(&CALENDAR_CLOCK)
        .on_press(|ui: &mut Ui, tx: &mut Tx| schedule::submit_custom(ui, tx))
        .build(look);
    Dialog::new("compose-time", "Pick date and time")
        .description(format!(
            "The email will use one fixed instant. Times are shown in {zone}."
        ))
        .child(fields(ui, look, custom, layer))
        .footer([cancel, take])
        .build(
            look,
            true,
            |ui: &mut Ui, tx| schedule::close_custom(ui, tx),
            layer,
        );
}

fn fields(ui: &Ui, look: Look, custom: &Custom, layer: &mut Vec<El>) -> El {
    let is_invalid = custom.error.is_some();
    let locale = ui.clock.locale();
    let labels = date_names::labels(locale);
    let mut popups = Vec::new();
    let date = DatePicker::new("compose-date", "Date", schedule::today(ui))
        .min(schedule::today(ui))
        .labels(labels.clone())
        .locale(Some(locale.tag()))
        .invalid(is_invalid)
        .focus_next(TimeInput::<Ui>::first_segment(TIME))
        .on_change(|ui: &mut Ui, _, _| schedule::edited(ui))
        .on_submit(|ui: &mut Ui, tx| schedule::submit_custom(ui, tx))
        .build(
            look,
            &custom.date,
            |ui: &mut Ui| &mut delivery(ui).custom.date,
            &mut popups,
        );
    let time = TimeInput::new(TIME, "Time", date_names::hour_cycle(locale))
        .labels(labels)
        .invalid(is_invalid)
        .on_change(|ui: &mut Ui, _, _| schedule::edited(ui))
        .on_submit(|ui: &mut Ui, tx| schedule::submit_custom(ui, tx))
        .build(look, &custom.time, |ui: &mut Ui| {
            &mut delivery(ui).custom.time
        });
    layer.append(&mut popups);
    let error = custom
        .error
        .as_ref()
        .map(|error| field_error(look, error.clone()).live_region(LiveRegion::Assertive));
    col()
        .items_stretch()
        .gap(12.0)
        .child(
            row()
                .items_start()
                .gap(12.0)
                .child(
                    Field::new(date)
                        .label("Date")
                        .build(look)
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0),
                )
                .child(Field::new(time).label("Time").build(look).w(112.0)),
        )
        .children(error)
}
