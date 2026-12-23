//! A time of day in segments: the hour, the minutes, and the half of the day
//! where the system counts to twelve.

use crate::font;
use crate::look::Look;
use crate::paint::radius;
use crate::theme::pct;
use crate::ui::input::field_box;
use crate::ui::surface::dimmed;
use crate::ui::{Give, Run};
use rune::{El, Key, KeyEvent, Tx, el, row, text};
use rune_headless::date_time::{
    DateLabels, SegmentState, TimeField, TimeSegment, TimeSeparator, seg_key,
};
use std::rc::Rc;

pub use rune_headless::date_time::{HourCycle, TimeFieldState as TimeState, TimeValue};

pub struct TimeInput<S> {
    key: String,
    name: String,
    cycle: HourCycle,
    labels: DateLabels,
    invalid: bool,
    disabled: bool,
    change: Option<Give<S, Option<TimeValue>>>,
    submit: Option<Run<S>>,
}

impl<S: 'static> TimeInput<S> {
    /// `cycle` is the system's, from `Cx::system_hour_cycle`.
    pub fn new(key: impl Into<String>, name: impl Into<String>, cycle: HourCycle) -> Self {
        Self {
            key: key.into(),
            name: name.into(),
            cycle,
            labels: DateLabels::default(),
            invalid: false,
            disabled: false,
            change: None,
            submit: None,
        }
    }

    /// The names of the segments, in the system's language.
    pub fn labels(mut self, labels: DateLabels) -> Self {
        self.labels = labels;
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

    /// Runs with `None` while the time is empty or partly typed.
    pub fn on_change(mut self, run: impl Fn(&mut S, Option<TimeValue>, &mut Tx) + 'static) -> Self {
        self.change = Some(Rc::new(run));
        self
    }

    /// Enter, as in any form.
    pub fn on_submit(mut self, run: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.submit = Some(Rc::new(run));
        self
    }

    /// What to give the focus to: the hour of the input keyed `key`.
    pub fn first_segment(key: &str) -> String {
        seg_key(key, TimeSegment::Hour.key_suffix())
    }

    pub fn build(
        self,
        look: Look,
        state: &TimeState,
        lens: impl Fn(&mut S) -> &mut TimeState + 'static,
    ) -> El {
        let theme = look.theme;
        let mut field = TimeField::new(state)
            .key(self.key)
            .label(self.name)
            .labels(self.labels)
            .hour_cycle(self.cycle)
            .invalid(self.invalid)
            .disabled(self.disabled)
            .on_edit(lens)
            .container(
                field_box(look, self.invalid)
                    .w_full()
                    .min_w(0.0)
                    .h(28.0)
                    .items_center()
                    .px(9.0),
            )
            .segments_container(row().items_center())
            .render_separator(move |separator| match separator {
                TimeSeparator::Colon => text(":")
                    .font(font::tabular(font::XS_RELAXED))
                    .color(theme.muted_foreground)
                    .unselectable()
                    .a11y_hidden(),
                TimeSeparator::Space => row().w(4.0).a11y_hidden(),
            })
            .render_segment(move |segment| part(look, &segment));
        if let Some(change) = self.change {
            field = field.on_change_tx(move |s: &mut S, value, tx: &mut Tx| change(s, value, tx));
        }
        let mut field = field.build();
        if let Some(submit) = self.submit {
            field = field.on_key_preview(move |s: &mut S, event: &KeyEvent, tx: &mut Tx| {
                let enters = event.key == Key::Enter;
                if enters {
                    submit(s, tx);
                }
                enters
            });
        }
        dimmed(look, field, self.disabled)
    }
}

fn part(look: Look, segment: &SegmentState<'_, TimeSegment>) -> El {
    let theme = look.theme;
    let mut part = row().h(19.5).center().radius(radius::SM).no_focus_ring();
    part = if segment.segment == TimeSegment::Period {
        part.px(2.0)
    } else {
        part.w(19.5)
    };
    if segment.active {
        part = part.fill(pct(theme.ring, 0.3));
    }
    let ink = if segment.placeholder {
        theme.muted_foreground
    } else {
        theme.foreground
    };
    if segment.active {
        // The field the original has here selects its text when it is entered.
        part = part.clip_rounded(radius::SM).child(
            el().absolute(2.5, 0.0)
                .size(14.5, 19.5)
                .fill(look.selection)
                .inert()
                .a11y_hidden(),
        );
    }
    part.child(
        text(segment.display.to_owned())
            .font(font::tabular(font::XS_RELAXED))
            .color(ink)
            .unselectable()
            .a11y_hidden(),
    )
}
