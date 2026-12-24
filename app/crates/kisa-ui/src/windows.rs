//! What belongs to one window, and opening and closing windows.
//!
//! All windows share one [`Ui`]. The main window's own state is always there, even while the window
//! is hidden. A conversation, an attachment and the Add account surface have theirs only while they
//! are open. A handler, a lens or an answer may still run just after its window closed: it then gets
//! a spare that nobody sees, and never has to ask.

use crate::account_setup::{self, AccountSetup};
use crate::backend::Job;
use crate::gate::Gate;
use crate::host::Placed;
use crate::nav;
use crate::preview::{self, Preview};
use crate::ui::Ui;
use crate::{
    compose, hotkeys, labels, mailbox, popup, reader, root, scheduled, search, settings, shell,
    templates, undo,
};
use kisa_contracts::{AccountSetupService, AttachmentPreviewService, ThreadKey};
use kisa_kit::fonts;
use kisa_kit::ui::confirm::Confirms;
use kisa_kit::ui::toast::Toasts;
use rune::{FontSmoothing, SharedWindowSpec, Titlebar, Tx};
use std::collections::VecDeque;
use std::sync::Arc;

pub use kisa_contracts::WindowId;

/// The main window. There is one, and it exists as long as the app runs.
pub const MAIN: WindowId = WindowId(1);
/// No window.
const GONE: WindowId = WindowId(0);
/// Its name in Rune, which is Rune's own for an app's first window.
pub const MAIN_KEY: &str = "main";
pub const MAIN_TITLE: &str = "Kisa";
pub const MAIN_SIZE: (f32, f32) = (900.0, 670.0);
pub const MAIN_MIN_SIZE: (f32, f32) = (860.0, 560.0);
/// As tall as every strip that stands in for a titlebar.
pub const TITLEBAR_HEIGHT: f32 = 42.0;
/// How far the macOS window buttons stand from the window's left and top edge.
pub const TRAFFIC_LIGHTS: (f32, f32) = (18.0, 14.0);

const CONVERSATION_SIZE: (f32, f32) = (760.0, 720.0);
const SMALL_MIN_SIZE: (f32, f32) = (520.0, 420.0);
const ACCOUNT_SETUP_KEY: &str = "add-account";

/// The strip at the top of every window that has one, with the traffic lights centred in it.
pub fn titlebar() -> Titlebar {
    Titlebar::new(TITLEBAR_HEIGHT).traffic_lights(TRAFFIC_LIGHTS.0, TRAFFIC_LIGHTS.1)
}

pub struct Windows {
    main: Box<Main>,
    /// The main window's is first and stays.
    open: Vec<Window>,
    issued: u64,
    spare: Box<Window>,
    spare_reader: Box<reader::State>,
    /// A window drawn in the main one's frame. Only a scene has one.
    pub(crate) stand_in: Option<WindowId>,
}

/// What only the main window has.
#[derive(Default)]
pub struct Main {
    pub gate: Gate,
    pub nav: nav::State,
    pub shell: shell::State,
    pub mailbox: mailbox::State,
    pub search: search::State,
    /// The conversation open over the mailbox.
    pub reader: Option<Box<reader::State>>,
    /// Those that may be opened next.
    pub ahead: reader::ahead::Ahead,
    pub compose: compose::State,
    pub scheduled: scheduled::State,
    pub templates: templates::State,
    pub settings: settings::State,
}

/// What every window has.
pub struct Window {
    pub id: WindowId,
    key: String,
    pub toasts: Toasts<Ui>,
    pub confirms: Confirms<Ui>,
    pub undo: undo::State,
    pub labels: labels::State,
    pub hotkeys: hotkeys::State,
    pub(crate) popup: Option<popup::Popup>,
    /// Whether it has the keyboard.
    pub is_focused: bool,
    is_visible: bool,
    content: Content,
    jobs: VecDeque<Job>,
}

enum Content {
    Main,
    Conversation(Box<reader::State>),
    Preview(Box<Preview>),
    AccountSetup(Box<AccountSetup>),
    /// A window that has closed.
    Gone,
}

/// What a window shows, for `root` to choose a view by.
pub enum Kind<'a> {
    Main,
    Conversation(&'a reader::State),
    Preview(&'a Preview),
    AccountSetup(&'a AccountSetup),
    Gone,
}

impl Window {
    fn new(id: WindowId, key: String, content: Content) -> Self {
        Self {
            id,
            key,
            toasts: Toasts::default(),
            confirms: Confirms::default(),
            undo: undo::State::default(),
            labels: labels::State::default(),
            hotkeys: hotkeys::State::default(),
            popup: None,
            is_focused: true,
            is_visible: true,
            content,
            jobs: VecDeque::new(),
        }
    }

    pub fn kind(&self) -> Kind<'_> {
        match &self.content {
            Content::Main => Kind::Main,
            Content::Conversation(state) => Kind::Conversation(state),
            Content::Preview(state) => Kind::Preview(state),
            Content::AccountSetup(state) => Kind::AccountSetup(state),
            Content::Gone => Kind::Gone,
        }
    }

    pub fn account_setup_mut(&mut self) -> Option<&mut AccountSetup> {
        match &mut self.content {
            Content::AccountSetup(state) => Some(state),
            _ => None,
        }
    }

    pub fn preview_mut(&mut self) -> Option<&mut Preview> {
        match &mut self.content {
            Content::Preview(state) => Some(state),
            _ => None,
        }
    }

    pub(crate) fn push_job(&mut self, job: Job) {
        self.jobs.push_back(job);
    }

    pub(crate) fn take_job(&mut self) -> Option<Job> {
        self.jobs.pop_front()
    }
}

impl Default for Windows {
    fn default() -> Self {
        let gone = || Window::new(GONE, String::new(), Content::Gone);
        Self {
            main: Box::default(),
            open: vec![Window::new(MAIN, MAIN_KEY.to_owned(), Content::Main)],
            issued: MAIN.0,
            spare: Box::new(gone()),
            spare_reader: Box::new(reader::State::spare()),
            stand_in: None,
        }
    }
}

impl Windows {
    /// By the name Rune knows it by: `cx.window_key()`, `tx.window_key()`.
    pub fn by_key(&self, key: Option<&str>) -> Option<&Window> {
        let key = key?;
        self.open.iter().find(|window| window.key == key)
    }

    /// The window an input came from. Hooks that Rune calls without saying which window use it;
    /// everything else carries its `win` along.
    pub fn of(&self, tx: &Tx) -> WindowId {
        self.id_of(tx.window_key())
    }

    /// The window of this name. A window that has closed gets an id nothing answers to, so what still
    /// arrives from it cannot reach the main window.
    pub(crate) fn id_of(&self, key: Option<&str>) -> WindowId {
        match key {
            None | Some(MAIN_KEY) => self.stand_in.unwrap_or(MAIN),
            key => self.by_key(key).map_or(GONE, |window| window.id),
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &Window> {
        self.open.iter()
    }

    /// Whether `tx` reaches this window. Scenes and tests run without one, and so do jobs that found
    /// no window; what they ask of a `Tx` leads nowhere either way.
    pub(crate) fn is_handling(&self, win: WindowId, tx: &Tx) -> bool {
        tx.window_key().is_none()
            || self.of(tx) == win
            || (win == MAIN && tx.window_key() == Some(MAIN_KEY))
    }

    /// Whether the window is there and draws frames.
    pub(crate) fn draws(&self, win: WindowId) -> bool {
        self.open
            .iter()
            .any(|window| window.id == win && window.is_visible)
    }

    fn get(&self, win: WindowId) -> Option<&Window> {
        self.open.iter().find(|window| window.id == win)
    }

    fn add(&mut self, key: String, content: Content) -> WindowId {
        self.issued += 1;
        let id = WindowId(self.issued);
        self.open.push(Window::new(id, key, content));
        id
    }
}

impl Ui {
    pub fn main(&self) -> &Main {
        &self.windows.main
    }

    pub fn main_mut(&mut self) -> &mut Main {
        &mut self.windows.main
    }

    /// `None` once it has closed.
    pub fn window(&self, win: WindowId) -> Option<&Window> {
        self.windows.get(win)
    }

    /// The window's own state, or a spare that nobody sees once it has closed.
    pub fn window_mut(&mut self, win: WindowId) -> &mut Window {
        let windows = &mut self.windows;
        if let Some(at) = windows.open.iter().position(|window| window.id == win) {
            return &mut windows.open[at];
        }
        *windows.spare = Window::new(GONE, String::new(), Content::Gone);
        &mut windows.spare
    }

    /// The conversation a window shows, wherever that is.
    pub fn reader(&self, win: WindowId) -> Option<&reader::State> {
        if win == MAIN {
            return self.windows.main.reader.as_deref();
        }
        match &self.windows.get(win)?.content {
            Content::Conversation(state) => Some(state),
            _ => None,
        }
    }

    /// The conversation a window shows, or a spare once it has closed.
    pub fn reader_mut(&mut self, win: WindowId) -> &mut reader::State {
        let windows = &mut self.windows;
        let shown = if win == MAIN {
            windows.main.reader.as_deref_mut()
        } else {
            windows
                .open
                .iter_mut()
                .find(|window| window.id == win)
                .and_then(|window| match &mut window.content {
                    Content::Conversation(state) => Some(&mut **state),
                    _ => None,
                })
        };
        match shown {
            Some(state) => state,
            None => {
                *windows.spare_reader = reader::State::spare();
                &mut windows.spare_reader
            }
        }
    }

    /// Every window with a conversation in it.
    pub fn reading(&self) -> Vec<WindowId> {
        self.windows
            .iter()
            .map(|window| window.id)
            .filter(|win| self.reader(*win).is_some())
            .collect()
    }
}

// ---------------------------------------------------------------- Opening and closing

/// Opens a conversation in its own window, or brings forward the one it has.
///
/// The app's `ShellPort` calls it and [`open_preview`], [`open_account_setup`], each through
/// `AppHandle::update`. Modules ask the engine (`open_thread_window`, `open_attachment_preview`,
/// `open_account_setup`) and never call these.
pub fn open_conversation(ui: &mut Ui, key: ThreadKey, tx: &mut Tx) {
    // Ids of two accounts can be the same, and neither may be read as part of the other.
    let name = format!(
        "thread\0{}\0{}",
        key.account_id.as_str(),
        key.thread_id.as_str()
    );
    if ui.windows.by_key(Some(&name)).is_some() {
        tx.focus_window(name);
        return;
    }
    let state = Box::new(reader::State::new(key));
    let win = ui.windows.add(name.clone(), Content::Conversation(state));
    let window = spec(&name, "Conversation — Kisa", CONVERSATION_SIZE)
        .min_size(SMALL_MIN_SIZE)
        .font_smoothing(fonts::MAIN_SMOOTHING);
    open(ui, Some(Placed::Conversation), window, tx);
    reader::opened(ui, win, tx);
}

/// Opens an attachment. `service` is all that window can do.
pub fn open_preview(
    ui: &mut Ui,
    title: &str,
    service: Arc<dyn AttachmentPreviewService>,
    tx: &mut Tx,
) {
    let name = format!("attachment\0{}", ui.windows.issued + 1);
    let win = ui.windows.add(name.clone(), Content::Gone);
    let state = ui.preview(win, service);
    ui.window_mut(win).content = Content::Preview(Box::new(state));
    let window = spec(&name, title, preview::SIZE)
        .min_size(SMALL_MIN_SIZE)
        .font_smoothing(FontSmoothing::On);
    open(ui, Some(Placed::Preview), window, tx);
}

/// Shows Add account over `service`, in place of the one that may be open.
pub fn open_account_setup(ui: &mut Ui, service: Arc<dyn AccountSetupService>, tx: &mut Tx) {
    let title = if service.target().sign_in_again.is_some() {
        "Sign in again — Kisa"
    } else {
        "Add account — Kisa"
    };
    if let Some(open) = ui.windows.by_key(Some(ACCOUNT_SETUP_KEY)) {
        let win = open.id;
        let setup = ui.account_setup(win, service);
        let window = ui.window_mut(win);
        if let Some(replaced) = window.account_setup_mut() {
            replaced.leave();
        }
        window.content = Content::AccountSetup(Box::new(setup));
        ui.in_window(win, tx, move |_, tx| tx.set_title(title));
        tx.focus_window(ACCOUNT_SETUP_KEY);
        return;
    }
    let win = ui.windows.add(ACCOUNT_SETUP_KEY.to_owned(), Content::Gone);
    let setup = ui.account_setup(win, service);
    ui.window_mut(win).content = Content::AccountSetup(Box::new(setup));
    let window = spec(ACCOUNT_SETUP_KEY, title, account_setup::SIZE)
        .min_size(account_setup::SIZE)
        .font_smoothing(FontSmoothing::On);
    open(ui, None, window, tx);
    ui.in_window(win, tx, move |ui, tx| {
        if let Some(setup) = ui.window_mut(win).account_setup_mut() {
            setup.opened(tx);
        }
    });
}

/// Brings Add account forward, if it is open.
pub fn focus_account_setup(ui: &Ui, tx: &mut Tx) {
    if ui.windows.by_key(Some(ACCOUNT_SETUP_KEY)).is_some() {
        tx.focus_window(ACCOUNT_SETUP_KEY);
    }
}

/// Takes Add account down after a sign-in. Its service is not told.
pub fn close_account_setup(ui: &mut Ui, tx: &mut Tx) {
    let open = ui.windows.by_key(Some(ACCOUNT_SETUP_KEY));
    if let Some(win) = open.map(|window| window.id) {
        close(ui, win, tx);
    }
}

/// Closes a window from anywhere.
pub fn close(ui: &mut Ui, win: WindowId, tx: &mut Tx) {
    ui.in_window(win, tx, |_, tx| tx.close_window());
}

fn open(ui: &Ui, kind: Option<Placed>, mut window: SharedWindowSpec<Ui>, tx: &mut Tx) {
    if let Some(at) = kind.and_then(|kind| ui.host.last_place(kind)) {
        window = window.window_placement(at);
    }
    tx.open_shared_window(window.on_placement(root::on_placement));
    ui.host.windows_changed(true);
}

fn spec(key: &str, title: &str, size: (f32, f32)) -> SharedWindowSpec<Ui> {
    SharedWindowSpec::new(key, title, size, root::view)
        .titlebar(titlebar())
        .poll(root::poll)
        .on_key(hotkeys::on_key)
        .on_key_capture(hotkeys::on_key_capture)
        .on_focus(root::on_focus)
        .on_mods(hotkeys::on_mods)
        .on_visibility(root::on_visibility)
        .on_close(root::on_close)
}

/// Called when a window's frame goes away, however it went.
pub(crate) fn closed(ui: &mut Ui, win: WindowId, tx: &mut Tx) {
    // The main window's state outlives it: macOS closes it and opens it again from the Dock.
    if win == MAIN || win == GONE {
        return;
    }
    if ui.reader(win).is_some() {
        reader::closing(ui, win, tx);
    }
    if let Some(at) = ui.windows.open.iter().position(|window| window.id == win) {
        let mut window = ui.windows.open.remove(at);
        // Closed by its own button, so nothing has told the service yet. Told twice, it ignores the
        // second.
        if let Some(setup) = window.account_setup_mut() {
            setup.leave();
        }
        // What was still on its way for it may matter to everybody.
        let mut nowhere = Tx::default();
        for job in window.jobs {
            job(ui, &mut nowhere);
        }
    }
    ui.service().window_closed(win);
    ui.host.windows_changed(ui.windows.open.len() > 1);
}

pub(crate) fn visibility_changed(ui: &mut Ui, win: WindowId, is_visible: bool) {
    ui.window_mut(win).is_visible = is_visible;
}
