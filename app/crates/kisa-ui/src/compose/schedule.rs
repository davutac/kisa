//! When the email goes: now, or at a time that was picked.
//!
//! Picking a time sends nothing yet. It shows beside the big button, which then schedules.

use super::letter::{Message, Place, Work, draft, letter_for};
use super::scheduled;
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{EpochMs, ScheduleRequest, ScheduledKey};
use kisa_kit::ui::date_picker::{DateState, DateValue};
use kisa_kit::ui::menu::MenuState;
use kisa_kit::ui::time_input::{TimeInput, TimeState, TimeValue};
use kisa_kit::ui::toast::{Toast, ToastKind};
use kisa_shared::schedule::{initial_custom_schedule, resolve_schedule_time};
use rune::Tx;

/// The big button that sends or schedules.
pub(super) const SEND_KEY: &str = "compose-send";
/// The button with the menu of times, which the kit names after its menu.
const MENU_BUTTON: &str = "compose-schedule-trigger";
pub(super) const TIME_KEY: &str = "compose-custom-time";

#[derive(Default)]
pub(crate) struct Delivery {
    pub picked: Option<EpochMs>,
    pub menu: MenuState,
    /// The dialog for a date and time of the user's own.
    pub custom: Custom,
}

pub(crate) struct Custom {
    pub is_open: bool,
    pub date: DateState,
    pub time: TimeState,
    pub error: Option<String>,
}

impl Default for Custom {
    fn default() -> Self {
        Self {
            is_open: false,
            date: DateState::new(None, None),
            time: TimeState::default(),
            error: None,
        }
    }
}

pub(crate) fn pick(ui: &mut Ui, at: EpochMs, tx: &mut Tx) {
    let delivery = &mut ui.main_mut().compose.delivery;
    delivery.picked = Some(at);
    delivery.menu.close();
    delivery.custom.is_open = false;
    tx.focus(SEND_KEY, false);
}

pub(crate) fn clear(ui: &mut Ui, tx: &mut Tx) {
    ui.main_mut().compose.delivery.picked = None;
    tx.focus(SEND_KEY, false);
}

/// Opens the dialog at the time picked before, or at the next half hour.
pub(crate) fn open_custom(ui: &mut Ui, tx: &mut Tx) {
    let dates = ui.clock.dates();
    let zone = dates.time_zone();
    let at = ui
        .main()
        .compose
        .delivery
        .picked
        .unwrap_or_else(|| initial_custom_schedule(ui.clock.now(), zone));
    let local = zone.to_datetime(jiff::Timestamp::from_millisecond(at).unwrap_or_default());
    let date = to_value(local.date());
    let time = TimeValue::new(
        local.hour().unsigned_abs(),
        local.minute().unsigned_abs(),
        0,
    );
    let locale = ui.clock.locale().tag();
    let delivery = &mut ui.main_mut().compose.delivery;
    delivery.menu.close();
    delivery.custom = Custom {
        is_open: true,
        date: DateState::new(date, Some(locale)),
        time: TimeState::new(time),
        error: None,
    };
    tx.focus(TimeInput::<Ui>::first_segment(TIME_KEY), false);
}

pub(super) fn close_custom(ui: &mut Ui, tx: &mut Tx) {
    ui.main_mut().compose.delivery.custom.is_open = false;
    tx.focus(MENU_BUTTON, false);
}

/// The user changed the date or the time, which may have been wrong.
pub(super) fn edited(ui: &mut Ui) {
    ui.main_mut().compose.delivery.custom.error = None;
}

/// Takes the date and time of the dialog, or says in it what is wrong with them.
pub(crate) fn submit_custom(ui: &mut Ui, tx: &mut Tx) {
    let now = ui.clock.now();
    let dates = ui.clock.dates();
    let custom = &mut ui.main_mut().compose.delivery.custom;
    if !custom.is_open {
        return;
    }
    // The date's value is still the one from before a text that is no date.
    let day = custom
        .date
        .value()
        .filter(|_| !custom.date.is_refused())
        .and_then(to_civil);
    let time = custom
        .time
        .value()
        .map(|time| format!("{:02}:{:02}", time.hour(), time.minute()))
        .unwrap_or_default();
    match resolve_schedule_time(day, &time, now, dates.time_zone()) {
        Ok(at) => pick(ui, at, tx),
        Err(error) => custom.error = Some(error.to_string()),
    }
}

pub(super) fn today(ui: &Ui) -> DateValue {
    let today = ui.clock.dates().day(ui.clock.now());
    to_value(today).expect("today is a day of the calendar")
}

fn to_value(day: jiff::civil::Date) -> Option<DateValue> {
    DateValue::new(
        i32::from(day.year()),
        day.month().unsigned_abs(),
        day.day().unsigned_abs(),
    )
}

pub(super) fn to_civil(date: DateValue) -> Option<jiff::civil::Date> {
    let year = i16::try_from(date.year()).ok()?;
    let month = i8::try_from(date.month()).ok()?;
    let day = i8::try_from(date.day()).ok()?;
    jiff::civil::Date::new(year, month, day).ok()
}

/// Schedules the email in the form. The caller has checked that it is complete.
pub(crate) fn schedule(ui: &mut Ui, at: EpochMs, tx: &mut Tx) {
    if ui.main().compose.scheduled.is_some() {
        scheduled::reschedule(ui, at, tx);
        return;
    }
    let Some(draft) = draft(ui, Message::New) else {
        return;
    };
    let Some(account_id) = draft.account_id.clone() else {
        return;
    };
    let letter = &mut ui.main_mut().compose.letter;
    letter.work = Some(Work::Scheduling);
    let stamp = letter.stamp();
    let draft_id = draft.id.clone();
    let request = ScheduleRequest {
        key: ScheduledKey {
            account_id,
            draft_id: draft_id.clone(),
        },
        draft,
        scheduled_at: at,
    };
    ui.ask(
        MAIN,
        |service, done| service.schedule_mail(MAIN, request, done),
        move |ui, reply, tx| match reply {
            Ok(_) => {
                let when = ui.clock.dates().date_time(at);
                let toast = Toast::new(ToastKind::Success, "Email scheduled").description(when);
                ui.toast(MAIN, toast, tx);
                ui.main_mut().compose.stash.remove(&draft_id);
                if letter_for(ui, Place::New, stamp).is_some() {
                    super::finish(ui, tx);
                }
            }
            Err(error) => {
                if let Some(letter) = letter_for(ui, Place::New, stamp) {
                    letter.work = None;
                }
                ui.show_error(MAIN, error.message(), tx);
            }
        },
    );
}
