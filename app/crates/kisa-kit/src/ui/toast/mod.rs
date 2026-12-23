//! Short notices at the bottom right, over everything else.
//!
//! The screen keeps one [`Toasts`], mounts it last among the overlays, and
//! calls [`Toasts::poll`] from its own `poll`. Three show at once; the rest
//! wait behind them. A toast's time stands still while the pointer or the
//! focus is on the stack, while one is dragged, and while the window is in
//! the background.

mod countdown;
mod view;

use crate::ui::Lens;
use countdown::Countdown;
use rune::{Tx, WakeKey};
use std::rc::Rc;
use std::time::Duration;

/// How long a toast stays, unless it says otherwise.
pub const LIFE: Duration = Duration::from_secs(5);
/// Older ones show once these have gone.
const VISIBLE: usize = 3;

const LIFE_WAKE: WakeKey = WakeKey::new(0x6b69_7361_746f_6101);
const SECOND_WAKE: WakeKey = WakeKey::new(0x6b69_7361_746f_6102);

type Action<S> = Rc<dyn Fn(&mut S, &mut Tx)>;
type Dismissed<S> = Box<dyn FnOnce(&mut S, &mut Tx)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ToastId(u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastKind {
    Default,
    Success,
    Error,
    Info,
    Warning,
    /// Turns, and stays until it is updated or dismissed.
    Loading,
}

/// What a toast shows.
pub struct Toast<S> {
    kind: ToastKind,
    title: String,
    description: Option<String>,
    action: Option<(String, Action<S>)>,
    life: Option<Duration>,
    countdown: Option<Duration>,
    dismissed: Option<Dismissed<S>>,
}

impl<S: 'static> Toast<S> {
    pub fn new(kind: ToastKind, title: impl Into<String>) -> Self {
        Self {
            kind,
            title: title.into(),
            description: None,
            action: None,
            life: (kind != ToastKind::Loading).then_some(LIFE),
            countdown: None,
            dismissed: None,
        }
    }

    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// A button. Pressing it also closes the toast.
    pub fn action(
        mut self,
        label: impl Into<String>,
        run: impl Fn(&mut S, &mut Tx) + 'static,
    ) -> Self {
        self.action = Some((label.into(), Rc::new(run)));
        self
    }

    pub fn life(mut self, life: Duration) -> Self {
        self.life = Some(life);
        self
    }

    /// Fills the toast and counts the seconds down to a deadline this far
    /// away. The deadline is the wall clock's: it does not wait while the
    /// toast's own time stands still, because what it announces does not wait
    /// either.
    pub fn countdown(mut self, until: Duration) -> Self {
        self.life = Some(until);
        self.countdown = Some(until);
        self
    }

    /// Runs once, however the toast goes: its time, a swipe, Escape, its
    /// action, or the app.
    pub fn on_dismiss(mut self, run: impl FnOnce(&mut S, &mut Tx) + 'static) -> Self {
        self.dismissed = Some(Box::new(run));
        self
    }
}

/// The time a toast has left.
#[derive(Clone, Copy)]
enum Clock {
    Forever,
    Stopped { left: f64 },
    Running { due: f64 },
}

impl Clock {
    fn new(life: Option<Duration>) -> Self {
        life.map_or(Self::Forever, |life| Self::Stopped {
            left: life.as_secs_f64(),
        })
    }

    fn run(self, on: bool, now: f64) -> Self {
        match self {
            Self::Stopped { left } if on => Self::Running { due: now + left },
            Self::Running { due } if !on => Self::Stopped {
                left: (due - now).max(0.0),
            },
            same => same,
        }
    }
}

struct Entry<S> {
    id: ToastId,
    toast: Toast<S>,
    clock: Clock,
    countdown: Option<Countdown>,
    /// What it needs with all its text, once it was laid out.
    height: Option<f32>,
}

struct Swipe {
    id: ToastId,
    along_x: bool,
    offset: [f32; 2],
}

/// The toasts of one window.
pub struct Toasts<S> {
    /// Oldest first.
    entries: Vec<Entry<S>>,
    issued: u64,
    hovered: bool,
    focused: bool,
    away: bool,
    swipe: Option<Swipe>,
    /// Key of what had the focus before F6.
    back: Option<String>,
}

impl<S> Default for Toasts<S> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            issued: 0,
            hovered: false,
            focused: false,
            away: false,
            swipe: None,
            back: None,
        }
    }
}

impl<S: 'static> Toasts<S> {
    pub fn show(&mut self, tx: &mut Tx, toast: Toast<S>) -> ToastId {
        self.issued += 1;
        let id = ToastId(self.issued);
        self.entries.push(Entry {
            id,
            clock: Clock::new(toast.life),
            countdown: toast
                .countdown
                .map(|length| Countdown::new(length, tx.unix_ms())),
            toast,
            height: None,
        });
        tx.animated();
        self.settle(tx);
        id
    }

    pub fn success(&mut self, tx: &mut Tx, title: impl Into<String>) -> ToastId {
        self.show(tx, Toast::new(ToastKind::Success, title))
    }

    pub fn error(&mut self, tx: &mut Tx, title: impl Into<String>) -> ToastId {
        self.show(tx, Toast::new(ToastKind::Error, title))
    }

    pub fn info(&mut self, tx: &mut Tx, title: impl Into<String>) -> ToastId {
        self.show(tx, Toast::new(ToastKind::Info, title))
    }

    pub fn warning(&mut self, tx: &mut Tx, title: impl Into<String>) -> ToastId {
        self.show(tx, Toast::new(ToastKind::Warning, title))
    }

    pub fn loading(&mut self, tx: &mut Tx, title: impl Into<String>) -> ToastId {
        self.show(tx, Toast::new(ToastKind::Loading, title))
    }

    /// Puts `toast` in the place of the one shown, with its time starting
    /// over. `false`: that one has gone, and `toast` is dropped, as a notice
    /// the user closed must not come back.
    pub fn update(&mut self, tx: &mut Tx, id: ToastId, toast: Toast<S>) -> bool {
        let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) else {
            return false;
        };
        entry.clock = Clock::new(toast.life);
        entry.countdown = toast
            .countdown
            .map(|length| Countdown::new(length, tx.unix_ms()));
        let dismissed = entry.toast.dismissed.take();
        entry.toast = toast;
        if entry.toast.dismissed.is_none() {
            entry.toast.dismissed = dismissed;
        }
        tx.animated();
        self.settle(tx);
        true
    }

    pub fn is_shown(&self, id: ToastId) -> bool {
        self.entries.iter().any(|entry| entry.id == id)
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Tell it when the window gains or loses the focus
    /// (`El::on_window_focus` on the root).
    pub fn window_focus(&mut self, focused: bool, tx: &mut Tx) {
        self.away = !focused;
        self.settle(tx);
    }

    /// F6 takes the focus to the newest toast, and back from the toasts.
    pub fn focus(&mut self, tx: &mut Tx) -> bool {
        if tx.focus_within(view::REGION) {
            if let Some(back) = self.back.take() {
                tx.focus(back, true);
            }
            return true;
        }
        let Some(front) = self.entries.last() else {
            return false;
        };
        self.back = tx.focused().map(str::to_owned);
        tx.focus(view::toast_key(front.id), true);
        true
    }

    /// Closes one toast.
    pub fn dismiss(state: &mut S, lens: impl Fn(&mut S) -> &mut Self, id: ToastId, tx: &mut Tx) {
        let toasts = lens(state);
        let Some(at) = toasts.entries.iter().position(|entry| entry.id == id) else {
            return;
        };
        let entry = toasts.entries.remove(at);
        if toasts.swipe.as_ref().is_some_and(|swipe| swipe.id == id) {
            toasts.swipe = None;
        }
        let had_focus = tx.focus_within(&view::toast_key(id));
        if toasts.entries.is_empty() {
            toasts.hovered = false;
            toasts.focused = false;
            if let Some(back) = toasts.back.take().filter(|_| had_focus) {
                tx.focus(back, true);
            }
        } else if had_focus {
            // The focus goes on to a neighbour, never to nowhere.
            let next = at.min(toasts.entries.len() - 1);
            tx.focus(view::toast_key(toasts.entries[next].id), true);
        }
        tx.animated();
        toasts.settle(tx);
        if let Some(dismissed) = entry.toast.dismissed {
            dismissed(state, tx);
        }
    }

    /// Call it from the app's `poll`. `true` when something changed.
    pub fn poll(state: &mut S, lens: impl Fn(&mut S) -> &mut Self, tx: &mut Tx) -> bool {
        let now = tx.clock();
        let toasts = lens(state);
        let wall = tx.unix_ms();
        let mut changed = false;
        for entry in &mut toasts.entries {
            if let Some(countdown) = &mut entry.countdown {
                changed |= countdown.tick(wall);
            }
        }
        if changed {
            tx.animated();
        }
        let expired: Vec<_> = toasts
            .entries
            .iter()
            .filter(|entry| matches!(entry.clock, Clock::Running { due } if now + 1e-3 >= due))
            .map(|entry| entry.id)
            .collect();
        toasts.settle(tx);
        changed |= !expired.is_empty();
        for id in expired {
            Self::dismiss(state, &lens, id, tx);
        }
        changed
    }

    fn expanded(&self) -> bool {
        self.hovered || self.focused
    }

    /// Starts and stops the clocks after any change, and asks to be woken for
    /// the next thing that is due.
    fn settle(&mut self, tx: &mut Tx) {
        let now = tx.clock();
        let paused = self.expanded() || self.away || self.swipe.is_some();
        let hidden = self.entries.len().saturating_sub(VISIBLE);
        let mut due = f64::INFINITY;
        for (at, entry) in self.entries.iter_mut().enumerate() {
            entry.clock = entry.clock.run(!paused && at >= hidden, now);
            if let Clock::Running { due: at } = entry.clock {
                due = due.min(at);
            }
        }
        if due.is_finite() {
            tx.wake_at_key(LIFE_WAKE, due);
        } else {
            tx.cancel_wake(LIFE_WAKE);
        }
        let wall = tx.unix_ms();
        let second = self
            .entries
            .iter()
            .filter_map(|entry| entry.countdown.as_ref()?.next_change(wall))
            .min();
        match second {
            Some(at) => tx.wake_at_unix_key(SECOND_WAKE, at),
            None => tx.cancel_wake(SECOND_WAKE),
        }
    }

    fn lens_of(lens: impl Fn(&mut S) -> &mut Self + 'static) -> Lens<S, Self> {
        Rc::new(lens)
    }
}
