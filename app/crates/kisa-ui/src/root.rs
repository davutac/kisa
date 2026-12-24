//! The window: which view it draws, what lies over every view, and Rune's hooks.

use crate::account_setup::{self, Presentation};
use crate::backend::Post;
use crate::gate::{self, Stage};
use crate::host::Placed;
use crate::startup::{closing, login, splash};
use crate::ui::{Parts, Ui};
use crate::windows::{self, Kind, MAIN, Window, WindowId};
use crate::{
    compose, data, hotkeys, labels, nav, popup, preview, reader, settings, shell, templates,
};
use kisa_kit::ui::toast::Toasts;
use kisa_kit::{Look, fonts, window_root};
use rune::{App, AppSpec, Cx, El, KeyEvent, Tx, WindowPlacement, el};

/// A scene as Rune wants it.
pub type NamedScene = (&'static str, fn(&mut Ui));

/// The app with all its windows, for `kisa-app` and the scenes. `init` makes the state once Rune is
/// up; the `Post` it is given goes into [`Parts`].
pub fn app(scenes: &'static [NamedScene], init: impl FnOnce(Post) -> Parts + 'static) -> App<Ui> {
    let spec = AppSpec {
        min_size: Some(windows::MAIN_MIN_SIZE),
        scenes,
        setup: Some(Ui::set_waker),
        poll: Some(poll),
        on_key: Some(hotkeys::on_key),
        ..AppSpec::new(windows::MAIN_TITLE, windows::MAIN_SIZE, unset, view)
    };
    let app = App::new(fonts::with_fonts(spec))
        .titlebar(windows::titlebar())
        .font_smoothing(fonts::MAIN_SMOOTHING)
        // macOS leaves buttons out of Tab's way unless the user turns Keyboard navigation on, and
        // most never do. Every window opened later takes this over.
        .tab_visits_controls(true)
        .on_key_capture(on_key_capture)
        .on_modifiers(hotkeys::on_mods)
        .on_focus(on_focus)
        .on_popup_menu(popup::on_popup_menu)
        .on_visibility(on_visibility)
        .on_placement(on_placement);
    let post = Post::app(app.handle());
    app.init(move || Ui::new(init(post)))
}

/// `App::init` takes its place before the app runs.
fn unset() -> Ui {
    unreachable!("the app has an init of its own")
}

/// The view of every window.
pub fn view(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    let animations = ui.data.app_settings.get().animations_enabled;
    let look = Look::read(cx, data::theme::scheme(ui), animations);
    ui.motion.set(Some(look.motion));
    ui.is_dark.set(look.theme.dark);
    cx.zoom(ui.prefs.zoom());

    let win = ui.windows.id_of(cx.window_key());
    let Some(window) = ui.window(win) else {
        // It has closed and draws a last frame.
        return window_root(cx, look, el(), []);
    };
    let mut layer = Vec::new();
    let base = match window.kind() {
        Kind::Main => main(ui, look, cx, &mut layer),
        Kind::Conversation(_) => {
            let conversation = reader::window(ui, win, look, cx, &mut layer);
            shell::conversation_window(look, conversation)
        }
        Kind::Preview(state) => {
            let classic_bars = !cx.overlay_scroll_bars();
            preview::view(state, preview_lens(win), look, classic_bars)
        }
        Kind::AccountSetup(state) => account_setup::view(
            state,
            setup_lens(win),
            look,
            Presentation::Window,
            |_: &mut Ui, tx: &mut Tx| tx.close_window(),
            &mut layer,
        ),
        Kind::Gone => el(),
    };

    // From below to above.
    labels::dialog(ui, win, look, cx, &mut layer);
    window.confirms.build(
        look,
        move |ui: &mut Ui| &mut ui.window_mut(win).confirms,
        move |ui: &mut Ui| &mut ui.window_mut(win).toasts,
        &mut layer,
    );
    window.toasts.build(
        look,
        move |ui: &mut Ui| &mut ui.window_mut(win).toasts,
        &mut layer,
    );
    if ui.main().gate.is_closing() {
        layer.push(closing(look));
    }
    popup::build(ui, win, look, &mut layer);
    let base = base.fill(look.theme.background);
    let mut root = window_root(cx, look, base, layer);
    if ui.reader(win).is_some() {
        // A web view is drawn under Rune's canvas, through a hole in it. Where a message has no
        // background of its own, what shows is the window's colour, and messages lie on cards.
        root = root.fill(look.theme.card);
    }
    hotkeys::listen(root, win)
}

fn main(ui: &Ui, look: Look, cx: &mut Cx<Ui>, layer: &mut Vec<El>) -> El {
    let gate = &ui.main().gate;
    let retry = |ui: &mut Ui, _: &mut Tx| gate::start(ui);
    match &gate.stage {
        Stage::Starting => splash(look, None, retry),
        Stage::Failed(message) => splash(look, Some(message), retry),
        Stage::Login(state) => login(
            state,
            login_lens,
            look,
            gate.has_legacy_database,
            |ui: &mut Ui, tx: &mut Tx| shell::add_account(ui, tx),
        ),
        Stage::Open => {
            let page = shell::view(ui, look, cx, layer);
            settings::dialog(ui, look, cx, layer);
            page
        }
    }
}

// These lenses are given out only by views of the state they lead to. Rune drops a view's handlers
// with its elements, and the state changes only between frames.

fn login_lens(ui: &mut Ui) -> &mut crate::startup::Login {
    ui.main_mut()
        .gate
        .login_mut()
        .unwrap_or_else(|| unreachable!("the login screen is gone"))
}

fn preview_lens(win: WindowId) -> impl Fn(&mut Ui) -> &mut preview::Preview + Clone + 'static {
    move |ui| {
        ui.window_mut(win)
            .preview_mut()
            .unwrap_or_else(|| unreachable!("the attachment window is gone"))
    }
}

fn setup_lens(
    win: WindowId,
) -> impl Fn(&mut Ui) -> &mut account_setup::AccountSetup + Clone + 'static {
    move |ui| {
        ui.window_mut(win)
            .account_setup_mut()
            .unwrap_or_else(|| unreachable!("the Add account window is gone"))
    }
}

/// The start of every frame. It answers whether something changed that the view reads.
pub(crate) fn poll(ui: &mut Ui, clock: f64, tx: &mut Tx) -> bool {
    let win = ui.windows.of(tx);
    let mut changed = ui.run_jobs(win, clock, tx);
    changed |= Toasts::poll(ui, move |ui: &mut Ui| &mut ui.window_mut(win).toasts, tx);

    if win == MAIN {
        let motion = ui.motion.get();
        // Once a view has told in which colours messages will come.
        if motion.is_some() && !std::mem::replace(&mut ui.is_prepared, true) {
            reader::prepare(ui);
        }
        if let (Some(motion), Some(login)) = (motion, ui.main_mut().gate.login_mut()) {
            login.poll(clock, motion, tx);
        }
    }
    let is_covered = ui.is_covered(win);
    if ui.reader(win).is_some() && ui.reader_mut(win).cover(is_covered) {
        reader::covered_changed(ui, win, is_covered, tx);
        changed = true;
    }
    changed
}

/// The first to hear a key in any window. A tooltip has to hear it even while nothing has the
/// keyboard, so it cannot listen on an element.
fn on_key_capture(ui: &mut Ui, event: &KeyEvent, tx: &mut Tx) -> bool {
    shell::key_pressed(ui, event, tx);
    hotkeys::on_key_capture(ui, event, tx)
}

pub(crate) fn on_focus(ui: &mut Ui, is_focused: bool, tx: &mut Tx) {
    let win = ui.windows.of(tx);
    let window = ui.window_mut(win);
    window.is_focused = is_focused;
    window.toasts.window_focus(is_focused, tx);
    if is_focused {
        ui.host.focused();
    } else {
        hotkeys::forget_hold(ui, win);
    }
}

pub(crate) fn on_placement(ui: &mut Ui, at: WindowPlacement, tx: &mut Tx) -> bool {
    let win = ui.windows.of(tx);
    let placed = match ui.window(win).map(Window::kind) {
        Some(Kind::Main) => Some(Placed::Main),
        Some(Kind::Conversation(_)) => Some(Placed::Conversation),
        Some(Kind::Preview(_)) => Some(Placed::Preview),
        Some(Kind::AccountSetup(_) | Kind::Gone) | None => None,
    };
    if let Some(placed) = placed {
        ui.host.placed(placed, at);
    }
    false
}

pub(crate) fn on_visibility(ui: &mut Ui, is_visible: bool, tx: &mut Tx) {
    let win = ui.windows.of(tx);
    windows::visibility_changed(ui, win, is_visible);
    if !is_visible {
        hotkeys::forget_hold(ui, win);
        if win == MAIN {
            reader::ahead::forget(ui);
        }
    }
}

/// Lets go of what is being written before the app quits, and says through `then` whether it may.
/// Only the user's own answer can keep it open: a draft that cannot be saved does not.
pub fn prepare_to_quit(
    ui: &mut Ui,
    tx: &mut Tx,
    then: impl FnOnce(&mut Ui, bool, &mut Tx) + Send + 'static,
) {
    match nav::page(ui) {
        nav::Page::Templates => templates::prepare_to_leave(ui, tx, then),
        nav::Page::Compose => {
            compose::prepare_to_leave(ui, tx, move |ui, _, tx| then(ui, true, tx));
        }
        nav::Page::Mailbox | nav::Page::Scheduled => then(ui, true, tx),
    }
}

pub(crate) fn on_close(ui: &mut Ui, tx: &mut Tx) {
    let win = ui.windows.of(tx);
    windows::closed(ui, win, tx);
}
