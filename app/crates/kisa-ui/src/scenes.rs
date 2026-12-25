//! States to look at: each brings a fresh [`Ui`] over a `kisa_fake` world into one place, named after
//! the reference capture it is compared with.
//!
//! ```sh
//! cargo run -p kisa-ui --example kisa_ui_scenes -- \
//!     --snap out.png --scene inbox --size 900x670 --scale 2 --theme dark --settle
//! ```
//!
//! `--tree` in place of `--snap out.png` prints every element's box. Without either, the scene opens in
//! a window. A module lists its scenes in its own `scenes.rs`.
//!
//! Nothing here depends on time or on threads but the decoding of pictures: the engine answers at once,
//! the answers run with the next frame, and delays follow Rune's clock (`--at`).

use crate::backend::Post;
use crate::clock::Clock;
use crate::host::NoHost;
use crate::prefs::Prefs;
use crate::root;
use crate::ui::{Parts, Ui};
use crate::windows::MAIN;
use crate::{
    compose, labels, mailbox, reader, reply, scheduled, search, settings, shell, templates, undo,
    windows,
};
use jiff::tz::TimeZone;
use kisa_contracts::{AppTheme, StartupReply, ThreadKey, ThreadPageRequest};
use kisa_fake::{FakeKisaService, REFERENCE_NOW, Scenario};
use kisa_shared::dates::Locale;
use rune::Tx;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const DECODING: Duration = Duration::from_millis(400);

/// One state to look at.
#[derive(Clone, Copy)]
pub struct Scene {
    name: &'static str,
    scenario: Scenario,
    prepare: fn(&FakeKisaService),
    show: fn(&mut Ui, &mut Tx),
}

impl Scene {
    /// `show` runs in the first frame, once the app has started and the mailbox is there. It does what
    /// a user would, through the functions that buttons and keys call.
    pub const fn new(name: &'static str, show: fn(&mut Ui, &mut Tx)) -> Self {
        Self {
            name,
            scenario: Scenario::Reference,
            prepare: |_| {},
            show,
        }
    }

    /// The world it starts in, when that is not the captures'.
    #[must_use]
    pub const fn scenario(mut self, scenario: Scenario) -> Self {
        self.scenario = scenario;
        self
    }

    /// Changes the engine before the app starts: holds or fails a call, takes it offline.
    #[must_use]
    pub const fn prepare(mut self, prepare: fn(&FakeKisaService)) -> Self {
        self.prepare = prepare;
        self
    }
}

const FRAME: &[Scene] = &[
    Scene::new("starting", |_, _| {}).prepare(|fake| fake.hold(kisa_fake::Method::StartApp)),
    Scene::new("start-failed", |_, _| {}).prepare(|fake| {
        fake.set_startup_failure(Some(StartupReply::Failed {
            message: "Could not open the mail database.".to_owned(),
            reason: None,
            tag: None,
        }));
    }),
    Scene::new("login", |_, _| {}).scenario(Scenario::NoAccounts),
    Scene::new("login-legacy", |_, _| {})
        .scenario(Scenario::NoAccounts)
        .prepare(|fake| fake.set_legacy_database_notice(true)),
    Scene::new("closing", |ui, _| ui.main_mut().gate.is_closing = true),
    Scene::new("add-account", add_account),
];

const GROUPS: [&[Scene]; 12] = [
    FRAME,
    mailbox::scenes::SCENES,
    search::scenes::SCENES,
    reader::scenes::SCENES,
    labels::scenes::SCENES,
    compose::scenes::SCENES,
    reply::scenes::SCENES,
    scheduled::scenes::SCENES,
    templates::scenes::SCENES,
    settings::scenes::SCENES,
    shell::scenes::SCENES,
    undo::scenes::SCENES,
];

fn all() -> impl Iterator<Item = &'static Scene> {
    GROUPS.into_iter().flatten()
}

/// The program of the `kisa_ui_scenes` example.
pub fn run() {
    let table: Vec<root::NamedScene> = all()
        .map(|scene| (scene.name, enter_requested as fn(&mut Ui)))
        .collect();
    let started = Instant::now();
    root::app(Vec::leak(table), |_| parts(Scenario::Reference, |_| {}).0)
        // A picture is taken in no time at all, which leaves the threads that decode images none.
        .settle_ready(DECODING * 2, move |_| started.elapsed() > DECODING)
        .run();
}

/// Rune's scenes are functions without a name of their own, so the one asked for is read again.
fn enter_requested(ui: &mut Ui) {
    let mut args = std::env::args();
    let name = args
        .find_map(|arg| match arg.strip_prefix("--scene") {
            Some("") => Some(None),
            Some(rest) => rest.strip_prefix('=').map(|name| Some(name.to_owned())),
            None => None,
        })
        .and_then(|name| name.or_else(|| args.next()));
    if let Some(scene) = all().find(|scene| Some(scene.name) == name.as_deref()) {
        enter(ui, scene);
    }
}

fn enter(ui: &mut Ui, scene: &Scene) {
    let waker = ui.waker.clone();
    *ui = Ui::new(parts(scene.scenario, scene.prepare).0);
    ui.set_waker(waker);

    let show = scene.show;
    // After the answers that are waiting already, which bring the mailbox.
    ui.backend.post().job(Box::new(move |ui, tx| {
        ui.settle(tx);
        show(ui, tx);
        true
    }));
}

fn parts(scenario: Scenario, prepare: fn(&FakeKisaService)) -> (Parts, FakeKisaService) {
    let fake = FakeKisaService::with(scenario);
    prepare(&fake);
    let time_zone = TimeZone::get("Europe/Berlin").unwrap_or(TimeZone::UTC);
    // The computer that took the captures was German.
    let locale = Locale::from_languages(["de-DE"]);
    let mut prefs = Prefs::in_memory();
    // So that `--theme` decides.
    prefs.set_theme(AppTheme::System);
    // Its card would be in every sidebar with a model.
    prefs.set_answered_styles();
    let parts = Parts {
        service: Arc::new(fake.clone()),
        post: Post::stepped(),
        prefs,
        clock: Clock::fixed(REFERENCE_NOW, time_zone, locale),
        host: Box::new(NoHost),
    };
    (parts, fake)
}

/// A started app over a fake, for tests. Everything asked is answered by `ui.settle`.
#[cfg(test)]
pub(crate) fn started(scenario: Scenario) -> (Ui, FakeKisaService) {
    let (parts, fake) = parts(scenario, |_| {});
    let mut ui = Ui::new(parts);
    ui.settle(&mut Tx::default());
    (ui, fake)
}

/// The first conversation in the Inbox whose subject contains `subject`.
pub fn find_thread(ui: &Ui, subject: &str) -> ThreadKey {
    let found = Arc::new(Mutex::new(None));
    let answer = Arc::clone(&found);
    let subject = subject.to_owned();
    let request = ThreadPageRequest {
        account_ids: ui.data.accounts.ids(),
        ..ThreadPageRequest::default()
    };
    // A fake answers inside the call.
    ui.service().list_cached_thread_page(
        request,
        Box::new(move |reply| {
            let threads = reply.map(|page| page.threads).unwrap_or_default();
            let thread = threads
                .into_iter()
                .find(|thread| thread.subject.contains(&subject));
            if let Ok(mut answer) = answer.lock() {
                *answer = thread.map(|thread| thread.key());
            }
        }),
    );
    found
        .lock()
        .ok()
        .and_then(|mut found| found.take())
        .expect("the scene's conversation is in the Inbox")
}

/// Draws the window opened last in the frame of the main one, since a picture shows one window.
pub(crate) fn stand_in(ui: &mut Ui) {
    if let Some(window) = ui.windows.iter().last().filter(|window| window.id != MAIN) {
        ui.windows.stand_in = Some(window.id);
    }
}

/// Draws an Add account window. The fake makes its service without a shell.
fn add_account(ui: &mut Ui, tx: &mut Tx) {
    let fake = FakeKisaService::with(Scenario::NoAccounts);
    if let Ok(service) = fake.account_setup(None) {
        windows::open_account_setup(ui, service, tx);
        stand_in(ui);
    }
}
