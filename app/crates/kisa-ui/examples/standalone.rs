//! The screens that stand alone, on services that answer from memory:
//!
//!   cargo run -p kisa-ui --example standalone -- --scene login
//!   cargo run -p kisa-ui --example standalone -- --snap out.png --scene setup-imap --size 440x600 --scale 2 --theme dark --settle
//!
//! In the setup scenes a password of `wrong` is refused, any other one waits.

#[path = "standalone/files.rs"]
mod files;
#[path = "standalone/services.rs"]
mod services;

use kisa_contracts::{AccountId, SetupTarget, SignInAgain, SignInMethod, WindowId};
use kisa_kit::motion::Motion;
use kisa_kit::{Look, fonts, window_root};
use kisa_ui::account_setup::{self, AccountSetup, Presentation};
use kisa_ui::preview::{self, Preview};
use kisa_ui::startup::{Dice, Login, Tiles, closing, login, splash};
use rune::{App, AppSpec, ColorScheme, Cx, El, FontSmoothing, ImageCache, Tx, Waker, el};
use services::{Answers, FakePreview, FakeSetup};
use std::cell::Cell;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Job = Box<dyn FnOnce(&mut Stage, &mut Tx) + Send>;

/// What the screens call from any thread to change their state on the UI's.
type Poster<X> = dyn Fn(Box<dyn FnOnce(&mut X, &mut Tx) + Send>) + Send + Sync;

enum Screen {
    Blank,
    Splash(Option<&'static str>),
    Closing,
    Login(Login, bool),
    Setup(Box<AccountSetup>, Presentation),
    Preview(Preview),
}

struct Stage {
    screen: Screen,
    /// Brings up the scene that was asked for, once there is a waker.
    scene: Option<fn(&mut Stage, &mut Tx)>,
    waker: Option<Waker>,
    jobs: (Sender<Job>, Receiver<Job>),
    animations: bool,
    motion: Cell<Option<Motion>>,
}

impl Default for Stage {
    fn default() -> Self {
        Self {
            screen: Screen::Blank,
            scene: Some(|stage, _| stage.login(false)),
            waker: None,
            jobs: channel(),
            animations: true,
            motion: Cell::new(None),
        }
    }
}

impl Stage {
    fn waker(&self) -> Waker {
        self.waker.clone().unwrap_or_else(|| Arc::new(|| {}))
    }

    fn poster<X: 'static>(&self, find: fn(&mut Stage) -> Option<&mut X>) -> Arc<Poster<X>> {
        let jobs = Mutex::new(self.jobs.0.clone());
        let waker = self.waker();
        Arc::new(move |change| {
            let job: Job = Box::new(move |stage, tx| {
                if let Some(screen) = find(stage) {
                    change(screen, tx);
                }
            });
            if let Ok(jobs) = jobs.lock() {
                let _ = jobs.send(job);
            }
            waker();
        })
    }

    fn login(&mut self, legacy: bool) {
        let images = ImageCache::new(self.waker());
        let tiles = Tiles::with_dice(Dice::seeded(7));
        self.screen = Screen::Login(Login::with_tiles(&images, tiles), legacy);
    }

    fn setup(&mut self, target: SetupTarget, presentation: Presentation, tx: &mut Tx) {
        let post = self.poster(setup_of_stage);
        let setup = AccountSetup::new(Arc::new(FakeSetup::new(target)), post);
        setup.opened(tx);
        self.screen = Screen::Setup(Box::new(setup), presentation);
    }

    fn preview(&mut self, answers: Answers) {
        let post = self.poster(preview_of_stage);
        let images = ImageCache::new(self.waker());
        let service = Arc::new(FakePreview(answers));
        self.screen = Screen::Preview(Preview::new(service, WindowId(1), images, post));
    }

    fn poll(&mut self, clock: f64, tx: &mut Tx) -> bool {
        let mut changed = false;
        if let Some(scene) = self.scene.take() {
            scene(self, tx);
            changed = true;
        }
        if let (Screen::Login(login, _), Some(motion)) = (&mut self.screen, self.motion.get()) {
            login.poll(clock, motion, tx);
        }
        // A picture is taken in no time at all, which leaves other threads none.
        let decoding = matches!(self.screen, Screen::Preview(_));
        let until = Instant::now() + if decoding { settling() } else { Duration::ZERO };
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let Ok(job) = self.jobs.1.recv_timeout(left) else {
                return changed;
            };
            job(self, tx);
            changed = true;
        }
    }
}

fn settling() -> Duration {
    let snapping = std::env::args().any(|arg| arg == "--snap" || arg == "--tree");
    Duration::from_millis(if snapping { 150 } else { 0 })
}

fn setup_of_stage(stage: &mut Stage) -> Option<&mut AccountSetup> {
    match &mut stage.screen {
        Screen::Setup(setup, _) => Some(setup),
        _ => None,
    }
}

fn preview_of_stage(stage: &mut Stage) -> Option<&mut Preview> {
    match &mut stage.screen {
        Screen::Preview(preview) => Some(preview),
        _ => None,
    }
}

// The lenses below are only given out while their screen shows.

fn login_lens(stage: &mut Stage) -> &mut Login {
    match &mut stage.screen {
        Screen::Login(login, _) => login,
        _ => unreachable!("the login screen is gone"),
    }
}

fn setup_lens(stage: &mut Stage) -> &mut AccountSetup {
    setup_of_stage(stage).unwrap_or_else(|| unreachable!("the setup is gone"))
}

fn preview_lens(stage: &mut Stage) -> &mut Preview {
    preview_of_stage(stage).unwrap_or_else(|| unreachable!("the preview is gone"))
}

fn view(stage: &Stage, cx: &mut Cx<Stage>) -> El {
    let look = Look::read(cx, ColorScheme::System, stage.animations);
    stage.motion.set(Some(look.motion));
    let mut layer = Vec::new();
    let screen = match &stage.screen {
        Screen::Blank => el(),
        Screen::Splash(error) => splash(look, *error, |stage: &mut Stage, _: &mut Tx| {
            stage.screen = Screen::Splash(None);
        }),
        Screen::Closing => closing(look),
        Screen::Login(state, legacy) => login(
            state,
            login_lens,
            look,
            *legacy,
            |stage: &mut Stage, tx: &mut Tx| stage.setup(anyone(), Presentation::Window, tx),
        ),
        Screen::Setup(state, presentation) => account_setup::view(
            state,
            setup_lens,
            look,
            *presentation,
            |stage: &mut Stage, _: &mut Tx| stage.login(false),
            &mut layer,
        ),
        Screen::Preview(state) => preview::view(state, preview_lens, look, true),
    };
    window_root(cx, look, screen, layer)
}

fn anyone() -> SetupTarget {
    SetupTarget {
        microsoft_available: true,
        sign_in_again: None,
    }
}

fn again(address: &str, method: SignInMethod) -> SetupTarget {
    SetupTarget {
        microsoft_available: true,
        sign_in_again: AccountId::new(address)
            .ok()
            .map(|account_id| SignInAgain { account_id, method }),
    }
}

fn main() {
    let spec = AppSpec {
        scenes: &[
            ("splash", |s: &mut Stage| {
                s.scene = Some(|s, _| s.screen = Screen::Splash(None));
            }),
            ("splash-error", |s: &mut Stage| {
                s.scene = Some(|s, _| {
                    s.screen = Screen::Splash(Some("Could not open the mail database."));
                });
            }),
            ("closing", |s: &mut Stage| {
                s.scene = Some(|s, _| s.screen = Screen::Closing);
            }),
            ("login", |s: &mut Stage| {
                s.scene = Some(|s, _| s.login(false))
            }),
            ("login-legacy", |s: &mut Stage| {
                s.scene = Some(|s, _| s.login(true))
            }),
            ("setup", |s: &mut Stage| {
                s.scene = Some(|s, tx| s.setup(anyone(), Presentation::Sheet, tx));
            }),
            ("setup-window", |s: &mut Stage| {
                s.scene = Some(|s, tx| s.setup(anyone(), Presentation::Window, tx));
            }),
            ("setup-no-microsoft", |s: &mut Stage| {
                s.scene = Some(|s, tx| {
                    let target = SetupTarget {
                        microsoft_available: false,
                        sign_in_again: None,
                    };
                    s.setup(target, Presentation::Sheet, tx);
                });
            }),
            ("setup-again", |s: &mut Stage| {
                s.scene = Some(|s, tx| {
                    let target = again("mara@example.com", SignInMethod::Password);
                    s.setup(target, Presentation::Sheet, tx);
                });
            }),
            ("setup-again-microsoft", |s: &mut Stage| {
                s.scene = Some(|s, tx| {
                    let target = again("mara@example.com", SignInMethod::Microsoft);
                    s.setup(target, Presentation::Sheet, tx);
                });
            }),
            ("preview-loading", |s: &mut Stage| {
                s.scene = Some(|s, _| s.preview(Answers::Never));
            }),
            ("preview-failed", |s: &mut Stage| {
                s.scene = Some(|s, _| s.preview(Answers::Fails));
            }),
            ("preview-image", |s: &mut Stage| {
                s.scene = Some(|s, _| s.preview(Answers::Gives(files::picture)));
            }),
            ("preview-broken-image", |s: &mut Stage| {
                s.scene = Some(|s, _| s.preview(Answers::Gives(files::broken_picture)));
            }),
            ("preview-pdf", |s: &mut Stage| {
                s.scene = Some(|s, _| s.preview(Answers::Gives(files::brand_pdf)));
            }),
            ("preview-long-pdf", |s: &mut Stage| {
                s.scene = Some(|s, _| s.preview(Answers::Gives(files::long_pdf)));
            }),
            ("preview-broken-pdf", |s: &mut Stage| {
                s.scene = Some(|s, _| s.preview(Answers::Gives(files::broken_pdf)));
            }),
        ],
        setup: Some(|s, waker| s.waker = Some(waker)),
        poll: Some(Stage::poll),
        ..AppSpec::new("Kisa", (900.0, 670.0), Stage::default, view)
    };
    // The setup and attachment windows never asked for thin text.
    let own_window =
        std::env::args().any(|arg| arg.starts_with("setup") || arg.starts_with("preview"));
    let smoothing = if own_window {
        FontSmoothing::On
    } else {
        fonts::MAIN_SMOOTHING
    };
    App::new(fonts::with_fonts(spec))
        .font_smoothing(smoothing)
        .run();
}
