//! A date to type, or to pick from a calendar.

use crate::font;
use crate::icons::lucide::{CALENDAR_DAYS, CHEVRON_LEFT, CHEVRON_RIGHT};
use crate::look::Look;
use crate::paint::radius;
use crate::popup::popup_shell;
use crate::ui::button::{Button, Size, Variant};
use crate::ui::date_text;
use crate::ui::input::{Input, field_box_for, put_text};
use crate::ui::popover::popover_panel;
use crate::ui::surface::dimmed;
use crate::ui::{Give, Lens, Run};
use rune::{Align, El, HasPopup, Key, KeyEvent, Side, TextEdit, Tx, col, el, row, text};
use rune_headless::date_time::{
    CalendarDayState, CalendarMonth, CalendarNavAction, CalendarWeekdayState, DateFieldFormat,
    DatePicker as Calendar, DatePickerState as CalendarState, Weekday, day_key,
};
use rune_headless::{Dismiss, content_key, scrim_key, trigger_key};
use std::rc::Rc;

pub use rune_headless::date_time::{DateLabels, DateValue};

const CELL: f32 = 24.0;

/// The date, the text it is typed as, and whether the calendar is open.
pub struct DateState {
    value: Option<DateValue>,
    text: TextEdit,
    calendar: CalendarState,
    open: bool,
    refused: bool,
    format: DateFieldFormat,
}

impl DateState {
    /// `locale` is the system's, from `Cx::locale`: it decides how the date
    /// is written.
    pub fn new(value: Option<DateValue>, locale: Option<&str>) -> Self {
        let format = locale
            .and_then(DateFieldFormat::try_from_locale)
            .unwrap_or_default();
        Self {
            value,
            text: TextEdit::new(written(value, &format)),
            calendar: CalendarState::new(value),
            open: false,
            refused: false,
            format,
        }
    }

    /// The last date that was accepted; `None` when the field was emptied.
    pub fn value(&self) -> Option<DateValue> {
        self.value
    }

    pub fn set(&mut self, value: Option<DateValue>) {
        self.value = value;
        put_text(&mut self.text, written(value, &self.format));
        self.calendar.set_selected(value);
        self.refused = false;
    }

    /// Whether the text is no date, or one that cannot be picked. The value
    /// is still the one from before, so a form must not be sent then.
    pub fn is_refused(&self) -> bool {
        self.refused
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Opens on the chosen day's month, or on today's.
    pub fn open(&mut self, today: DateValue) {
        self.calendar = CalendarState::with_focus(self.value, self.value.unwrap_or(today));
        self.open = true;
    }

    pub fn close(&mut self) {
        self.open = false;
    }
}

fn written(value: Option<DateValue>, format: &DateFieldFormat) -> String {
    value
        .map(|date| date.format_with(format))
        .unwrap_or_default()
}

pub struct DatePicker<S> {
    key: String,
    name: String,
    today: DateValue,
    min: Option<DateValue>,
    labels: DateLabels,
    first_day: Weekday,
    invalid: bool,
    disabled: bool,
    next: Option<String>,
    change: Option<Give<S, Option<DateValue>>>,
    submit: Option<Run<S>>,
}

impl<S: 'static> DatePicker<S> {
    pub fn new(key: impl Into<String>, name: impl Into<String>, today: DateValue) -> Self {
        Self {
            key: key.into(),
            name: name.into(),
            today,
            min: None,
            labels: DateLabels::default(),
            first_day: Weekday::Sunday,
            invalid: false,
            disabled: false,
            next: None,
            change: None,
            submit: None,
        }
    }

    /// Days before it can be neither picked nor typed.
    pub fn min(mut self, min: DateValue) -> Self {
        self.min = Some(min);
        self
    }

    /// The names of the months and days, in the system's language.
    pub fn labels(mut self, labels: DateLabels) -> Self {
        self.labels = labels;
        self
    }

    /// Decides the first day of the week.
    pub fn locale(mut self, locale: Option<&str>) -> Self {
        if let Some(day) = locale.and_then(Weekday::try_first_day_from_locale) {
            self.first_day = day;
        }
        self
    }

    pub fn invalid(mut self, invalid: bool) -> Self {
        self.invalid = invalid;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// What gets the focus once a day was picked. The calendar's button gets
    /// it otherwise, as after Escape.
    pub fn focus_next(mut self, key: impl Into<String>) -> Self {
        self.next = Some(key.into());
        self
    }

    pub fn on_change(mut self, run: impl Fn(&mut S, Option<DateValue>, &mut Tx) + 'static) -> Self {
        self.change = Some(Rc::new(run));
        self
    }

    /// Enter in the field, once the date was taken in.
    pub fn on_submit(mut self, run: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.submit = Some(Rc::new(run));
        self
    }

    pub fn build(
        self,
        look: Look,
        state: &DateState,
        lens: impl Fn(&mut S) -> &mut DateState + 'static,
        layer: &mut Vec<El>,
    ) -> El {
        let lens: Lens<S, DateState> = Rc::new(lens);
        let anchor = format!("{}-field", self.key);
        let button = trigger_key(&self.key);
        if state.open {
            let shut = Rc::clone(&lens);
            let surface = popup_shell(
                look,
                Side::Bottom,
                Align::Start,
                self.calendar(look, state, &lens, &button),
            )
            .key(content_key(&self.key))
            .role("dialog")
            .label(self.name.clone())
            .focus_return(&button);
            let surface = Dismiss::modal_tx(scrim_key(&self.key), move |s: &mut S, _: &mut Tx| {
                shut(s).close();
            })
            .mount_anchored(surface, &anchor, layer)
            .anchored(anchor.clone(), Side::Bottom, Align::Start, 4.0);
            layer.push(surface);
        }
        let field = field_box_for(look, &self.key, self.invalid || state.refused)
            .w_full()
            .min_w(0.0)
            .h(28.0)
            .items_center()
            .pl(9.0)
            .pr(3.0)
            .gap(8.0)
            .child(
                // The calendar lines up with the input, inside the border.
                el().key(anchor)
                    .pin(Some(1.0), Some(1.0), Some(25.0), Some(1.0))
                    .inert()
                    .a11y_hidden(),
            )
            .child(self.input(look, state, &lens))
            .child(self.button(look, state, lens, button));
        dimmed(look, field, self.disabled)
    }

    fn input(&self, look: Look, state: &DateState, lens: &Lens<S, DateState>) -> El {
        let (edited, typed, opened) = (Rc::clone(lens), Rc::clone(lens), Rc::clone(lens));
        let (left, entered) = (self.commit(lens), self.commit(lens));
        let submit = self.submit.clone();
        let (today, calendar) = (self.today, self.calendar_key());
        Input::new(self.key.clone(), &state.text)
            .name(self.name.clone())
            .font(font::tabular(font::XS_RELAXED))
            .invalid(self.invalid || state.refused)
            .disabled(self.disabled)
            .on_edit(move |s: &mut S| &mut edited(s).text)
            .on_change(move |s: &mut S, _: &mut Tx| typed(s).refused = false)
            .on_blur(left)
            .on_submit(move |s: &mut S, tx: &mut Tx| {
                entered(s, tx);
                if let Some(submit) = &submit {
                    submit(s, tx);
                }
            })
            .on_key(move |s: &mut S, event: &KeyEvent, tx: &mut Tx| {
                let opens = event.key == Key::Down && event.mods.alt;
                if opens {
                    open(opened(s), today, &calendar, tx);
                }
                opens
            })
            .bare(look)
    }

    /// Takes the text in, as leaving the field and Enter do.
    fn commit(&self, lens: &Lens<S, DateState>) -> impl Fn(&mut S, &mut Tx) + 'static {
        let lens = Rc::clone(lens);
        let change = self.change.clone();
        let (today, min, labels) = (self.today, self.min, self.labels.clone());
        move |s: &mut S, tx: &mut Tx| {
            let state = lens(s);
            let text = state.text.text.trim();
            if text == written(state.value, &state.format) {
                return;
            }
            let value = if text.is_empty() {
                None
            } else {
                let date = date_text::read(text, state.format.order(), &labels, today)
                    .filter(|date| min.is_none_or(|min| *date >= min));
                if date.is_none() {
                    state.refused = true;
                    return;
                }
                date
            };
            let changed = value != state.value;
            state.set(value);
            if changed && let Some(change) = &change {
                change(s, value, tx);
            }
        }
    }

    fn calendar_key(&self) -> String {
        format!("{}-calendar", self.key)
    }

    fn button(&self, look: Look, state: &DateState, lens: Lens<S, DateState>, key: String) -> El {
        let (today, calendar) = (self.today, self.calendar_key());
        let name = match state.value {
            Some(date) => format!("Choose date, {}", date.full_label_with(&self.labels)),
            None => "Choose date".to_owned(),
        };
        Button::icon_only("calendar", name, &CALENDAR_DAYS)
            .variant(Variant::Ghost)
            .size(Size::IconSm)
            .ink(look.theme.muted_foreground)
            .disabled(self.disabled)
            .popup(HasPopup::Dialog, state.open)
            .keyed(key)
            .on_press(move |s: &mut S, tx: &mut Tx| {
                let state = lens(s);
                if state.open {
                    state.close();
                } else {
                    open(state, today, &calendar, tx);
                }
            })
            .build(look)
    }

    fn calendar(
        &self,
        look: Look,
        state: &DateState,
        lens: &Lens<S, DateState>,
        button: &str,
    ) -> El {
        let theme = look.theme;
        let (edited, picked, escaped) = (Rc::clone(lens), Rc::clone(lens), Rc::clone(lens));
        let change = self.change.clone();
        let next = self.next.clone().unwrap_or_else(|| button.to_owned());
        let (weekdays, titles) = (self.labels.clone(), self.labels.clone());
        let weeks = weeks_of(state.calendar.view_month(), self.first_day);
        let mut calendar = Calendar::new(&state.calendar)
            .key(self.calendar_key())
            .label(self.name.clone())
            .labels(self.labels.clone())
            .today(self.today)
            .year_navigation(false)
            .first_day_of_week(self.first_day)
            .on_edit(move |s: &mut S| &mut edited(s).calendar)
            .on_escape(move |s: &mut S, _: &mut Tx| escaped(s).close())
            .on_select_tx(move |s: &mut S, date, tx: &mut Tx| {
                let state = picked(s);
                state.set(Some(date));
                state.close();
                tx.focus(next.clone(), true);
                if let Some(change) = &change {
                    change(s, Some(date), tx);
                }
            })
            .root_container(col().items_stretch().gap(8.0))
            .header_container(row().h(CELL).items_center().justify_between().gap(4.0))
            .grid_container(col().items_stretch().pb(4.0))
            .weekdays_row(row().mt(4.0))
            // The grid always has six weeks; Kisa shows those of the month.
            .render_week_row(move |week| {
                if week < weeks {
                    row().mt(4.0)
                } else {
                    row().h(0.0).clip_y().inert().a11y_hidden()
                }
            })
            .render_nav(move |nav| {
                let art = if nav.action == CalendarNavAction::PrevMonth {
                    &CHEVRON_LEFT
                } else {
                    &CHEVRON_RIGHT
                };
                Button::icon_only("step", nav.label, art)
                    .variant(Variant::Ghost)
                    .size(Size::IconSm)
                    .icon_size(16.0)
                    .disabled(!nav.active)
                    .build(look)
            })
            .render_heading(move |month| {
                row().child(
                    text(titles.month_title(month))
                        .font(font::medium(font::SM))
                        .color(theme.popover_foreground)
                        .unselectable(),
                )
            })
            .render_weekday(move |day: CalendarWeekdayState| {
                let letter: String = weekdays.weekday_full(day.weekday).chars().take(1).collect();
                row().w(CELL).h(CELL).center().child(
                    text(letter)
                        .font(font::px(12.8, 19.5))
                        .color(theme.muted_foreground)
                        .unselectable(),
                )
            })
            .render_empty_cell(|| row().w(CELL).h(CELL))
            .render_day(move |day| cell(look, day));
        if let Some(min) = self.min {
            calendar = calendar.min(min);
        }
        popover_panel(look).padding(12.0).child(calendar.build())
    }
}

/// The focus goes to the day the calendar opens on.
fn open(state: &mut DateState, today: DateValue, calendar: &str, tx: &mut Tx) {
    state.open(today);
    tx.focus(
        day_key(calendar, state.calendar.focused()),
        tx.focus_visible(),
    );
}

fn weeks_of(month: CalendarMonth, first_day: Weekday) -> usize {
    let start = month.first_day().weekday().num_days_from_sunday();
    let before = (start + 7 - first_day.num_days_from_sunday()) % 7;
    (usize::from(before) + usize::from(DateValue::days_in_month(month.year, month.month)))
        .div_ceil(7)
}

fn cell(look: Look, day: CalendarDayState) -> El {
    let theme = look.theme;
    let blocked = day.day_disabled || day.widget_disabled;
    let ink = if day.selected {
        theme.primary_foreground
    } else if blocked || !day.day.in_month {
        theme.muted_foreground
    } else {
        theme.popover_foreground
    };
    let mut cell = row()
        .w(CELL)
        .h(CELL)
        .center()
        .radius(radius::MD)
        .focus_ring(2.0, 0.0, theme.ring)
        .child(
            text(day.day.date.day().to_string())
                .font(font::sized(12.0, font::leading::NONE))
                .color(ink)
                .unselectable()
                .a11y_hidden(),
        );
    if day.selected {
        cell = cell.fill(theme.primary);
    } else if day.today {
        cell = cell.fill(theme.muted);
    } else if !blocked {
        cell = cell.hover_fill(theme.muted);
    }
    if blocked { cell.opacity(0.5) } else { cell }
}
