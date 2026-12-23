//! The way to the engine, and the way back onto the UI thread.
//!
//! The engine answers on any thread. Its answers, its events and every delay become jobs that run on
//! the UI thread in the order they were posted. In the app they go through Rune's `AppHandle`; in
//! scenes and tests they wait in a queue until the next frame, with time that only passes when Rune's
//! own clock does. So nothing here depends on real threads, and a scene is the same each time.

use crate::ui::Ui;
use crate::windows::{MAIN_KEY, WindowId};
use kisa_contracts::{
    AccountSetupService, AttachmentPreviewService, KisaService, Reply, Subscription,
};
use rune::{AppHandle, ImageCache, Tx, WakeKey};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// Work for the UI thread. It answers whether it changed anything the views read.
pub type Job = Box<dyn FnOnce(&mut Ui, &mut Tx) -> bool + Send>;

/// See [`Ui::poster`].
pub type Poster = Arc<dyn Fn(Box<dyn FnOnce(&mut Ui, &mut Tx) + Send>) + Send + Sync>;

/// Names the wake-up for the next stepped timer.
const NEXT_TIMER: WakeKey = WakeKey::new(0x6b69_7361);

/// Puts jobs on the UI thread, from any thread.
#[derive(Clone)]
pub struct Post(Way);

#[derive(Clone)]
enum Way {
    App(AppHandle<Ui>),
    Stepped(Arc<Mutex<Stepped>>),
}

#[derive(Default)]
struct Stepped {
    ready: VecDeque<Job>,
    /// Delays not yet started: they count from the frame that first sees them.
    waiting: Vec<(Duration, Job)>,
    timers: Vec<(f64, Job)>,
}

impl Post {
    /// For the running app. Take the handle with `App::handle` before the app runs.
    pub fn app(handle: AppHandle<Ui>) -> Self {
        Self(Way::App(handle))
    }

    /// For scenes and tests. Jobs run in the poll of the next frame, or when `Ui::settle` is called.
    pub fn stepped() -> Self {
        Self(Way::Stepped(Arc::default()))
    }

    pub fn job(&self, job: Job) {
        match &self.0 {
            Way::App(handle) => handle.update_if(job),
            Way::Stepped(queue) => lock(queue).ready.push_back(job),
        }
    }

    fn job_after(&self, delay: Duration, job: Job) {
        match &self.0 {
            Way::App(handle) => {
                let handle = handle.clone();
                let fire = move || handle.update_if(job);
                // It fails only when no thread can be started, and then nothing else runs either.
                let _ = rune::task::spawn_after("kisa-delay", delay, fire);
            }
            Way::Stepped(queue) => lock(queue).waiting.push((delay, job)),
        }
    }

    fn next_ready(&self) -> Option<Job> {
        match &self.0 {
            Way::App(_) => None,
            Way::Stepped(queue) => lock(queue).ready.pop_front(),
        }
    }

    /// Moves timers whose time has come to the jobs that are ready, and says when to look again.
    fn advance(&self, clock: f64) -> Option<f64> {
        let Way::Stepped(queue) = &self.0 else {
            return None;
        };
        let mut queue = lock(queue);
        let waiting = std::mem::take(&mut queue.waiting);
        queue.timers.extend(
            waiting
                .into_iter()
                .map(|(delay, job)| (clock + delay.as_secs_f64(), job)),
        );
        queue
            .timers
            .sort_by(|(one, _), (other, _)| one.total_cmp(other));
        let due = queue.timers.partition_point(|(due, _)| *due <= clock);
        let due: Vec<_> = queue.timers.drain(..due).collect();
        queue.ready.extend(due.into_iter().map(|(_, job)| job));
        queue.timers.first().map(|(due, _)| *due)
    }
}

/// A panic in one job must not take every later one with it.
fn lock(queue: &Mutex<Stepped>) -> std::sync::MutexGuard<'_, Stepped> {
    queue.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct Backend {
    service: Arc<dyn KisaService>,
    post: Post,
    _events: Subscription,
}

impl Backend {
    pub(crate) fn new(service: Arc<dyn KisaService>, post: Post, events: Subscription) -> Self {
        Self {
            service,
            post,
            _events: events,
        }
    }

    #[cfg(feature = "scenes")]
    pub(crate) fn post(&self) -> &Post {
        &self.post
    }
}

impl Ui {
    /// The engine, for calls that answer at once (`app_info`). Everything else goes through
    /// [`ask`](Self::ask).
    pub fn service(&self) -> &Arc<dyn KisaService> {
        &self.backend.service
    }

    /// Asks the engine for something on behalf of a window.
    ///
    /// ```ignore
    /// ui.ask(
    ///     win,
    ///     |service, done| service.load_thread(request, done),
    ///     move |ui, reply, tx| ui.reader_mut(win).loaded(number, reply, tx),
    /// );
    /// ```
    ///
    /// The answer always arrives later, never inside this call. `tx` is then the window's own, so
    /// focus, animations and closing reach the right one. If the window has closed or is hidden, the
    /// answer still arrives, with a `tx` that leads nowhere, because shared data may depend on it.
    /// Answers about the data all windows share are asked for [`MAIN`](crate::windows::MAIN).
    ///
    /// Whoever asks makes sure that the answer still matters: compare the conversation, or a number
    /// kept in the state, before you use it.
    pub fn ask<T: Send + 'static>(
        &self,
        win: WindowId,
        call: impl FnOnce(&dyn KisaService, kisa_contracts::Done<T>),
        then: impl FnOnce(&mut Self, Reply<T>, &mut Tx) + Send + 'static,
    ) {
        let post = self.backend.post.clone();
        call(
            &*self.backend.service,
            Box::new(move |reply| post.job(for_window(win, move |ui, tx| then(ui, reply, tx)))),
        );
    }

    /// [`ask`](Self::ask) for the few methods that cannot fail.
    pub fn ask_bare<T: Send + 'static>(
        &self,
        win: WindowId,
        call: impl FnOnce(&dyn KisaService, kisa_contracts::DoneBare<T>),
        then: impl FnOnce(&mut Self, T, &mut Tx) + Send + 'static,
    ) {
        let post = self.backend.post.clone();
        call(
            &*self.backend.service,
            Box::new(move |reply| post.job(for_window(win, move |ui, tx| then(ui, reply, tx)))),
        );
    }

    /// The way back for callbacks that are not the engine's, such as a web view's events: calls it with
    /// what to do, from any thread. It ends where an answer to [`ask`](Self::ask) does.
    pub fn poster(&self, win: WindowId) -> Poster {
        let post = self.backend.post.clone();
        Arc::new(move |job| post.job(for_window(win, job)))
    }

    /// The attachment window's state over its service.
    pub(crate) fn preview(
        &self,
        win: WindowId,
        service: Arc<dyn AttachmentPreviewService>,
    ) -> crate::preview::Preview {
        let post = self.poster(win);
        let changes: crate::preview::Post = Arc::new(move |change| {
            post(Box::new(move |ui, tx| {
                if let Some(preview) = ui.window_mut(win).preview_mut() {
                    change(preview, tx);
                }
            }));
        });
        crate::preview::Preview::new(service, win, ImageCache::new(self.waker.clone()), changes)
    }

    /// The Add account surface over its service. The surface asks its service itself, and nothing
    /// here ever sees what was typed into it.
    pub(crate) fn account_setup(
        &self,
        win: WindowId,
        service: Arc<dyn AccountSetupService>,
    ) -> crate::account_setup::AccountSetup {
        let post = self.poster(win);
        let changes: crate::account_setup::Post = Arc::new(move |change| {
            post(Box::new(move |ui, tx| {
                if let Some(setup) = ui.window_mut(win).account_setup_mut() {
                    change(setup, tx);
                }
            }));
        });
        crate::account_setup::AccountSetup::new(service, changes)
    }

    /// Runs something later. There is no way to stop it: keep a number in the state, count it up when
    /// the reason is gone, and compare.
    pub fn after(
        &self,
        win: WindowId,
        delay: Duration,
        then: impl FnOnce(&mut Self, &mut Tx) + Send + 'static,
    ) {
        self.backend.post.job_after(delay, for_window(win, then));
    }

    /// Runs `then` with the `Tx` of a window that is not the one being handled: to focus, animate or
    /// close it. At once when `tx` is that window's, else in its next frame.
    pub fn in_window(
        &mut self,
        win: WindowId,
        tx: &mut Tx,
        then: impl FnOnce(&mut Self, &mut Tx) + Send + 'static,
    ) {
        for_window(win, then)(self, tx);
    }

    /// Does what waits for the UI thread, without letting time pass. Scenes and tests call it after
    /// something that asked the engine; in the app Rune does it.
    pub fn settle(&mut self, tx: &mut Tx) -> bool {
        let mut changed = false;
        while let Some(job) = self.backend.post.next_ready() {
            changed |= job(self, tx);
        }
        changed
    }

    /// Called at the start of every frame of every window.
    pub(crate) fn run_jobs(&mut self, win: WindowId, clock: f64, tx: &mut Tx) -> bool {
        let mut changed = false;
        if tx.window_key().is_none_or(|key| key == MAIN_KEY) {
            let next = self.backend.post.advance(clock);
            changed |= self.settle(tx);
            // A job may have asked for a delay of its own.
            let next = match self.backend.post.advance(clock) {
                Some(later) => Some(next.map_or(later, |next| next.min(later))),
                None => next,
            };
            if let Some(due) = next {
                tx.wake_at_key(NEXT_TIMER, due);
            }
        }
        while let Some(job) = self.window_mut(win).take_job() {
            changed |= job(self, tx);
        }
        changed
    }
}

/// A job that hands itself on to the window it is for. State has to change even while that window
/// draws no frames, so only a window on screen makes it wait.
fn for_window(win: WindowId, then: impl FnOnce(&mut Ui, &mut Tx) + Send + 'static) -> Job {
    Box::new(move |ui, tx| {
        if ui.windows.is_handling(win, tx) {
            then(ui, tx);
        } else if ui.windows.draws(win) {
            ui.window_mut(win).push_job(Box::new(move |ui, tx| {
                then(ui, tx);
                true
            }));
        } else {
            then(ui, &mut Tx::default());
        }
        true
    })
}
