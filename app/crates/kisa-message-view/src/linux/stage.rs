//! One message: its page, off screen, and the strips of it Kisa has.
//!
//! The page is as wide as the message but only as tall as the part Kisa wants to show, and is
//! scrolled inside. Kisa draws the strips where they belong, so what is on screen moves with its
//! list at once and never waits for this program.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::mpsc::Sender;

use gtk::prelude::*;
use javascriptcore::ValueExt;
use kisa_message_view::navigation::{Decision, Request, decide};
use kisa_message_view::protocol::{Answer, Pointer, Report, STRIP, Size, Strip, View};
use webkit2gtk::{
    AuthenticationRequestExt, CookieAcceptPolicy, CookieManagerExt, FileChooserRequestExt,
    HardwareAccelerationPolicy, LoadEvent, NavigationPolicyDecision, NavigationPolicyDecisionExt,
    NavigationType, PermissionRequestExt, PolicyDecisionExt, PolicyDecisionType, SettingsExt,
    URIRequestExt, UserContentInjectedFrames, UserContentManager, UserContentManagerExt,
    UserScript, UserScriptInjectionTime, WebContext, WebContextExt, WebView, WebViewExt,
    WebsiteDataManager, WebsiteDataManagerExt,
};

use super::filters::Filters;
use super::input;

/// The world of Kisa's own scripts.
const WORLD: &str = "kisa";
/// Where the setup script reports to, and where this program's own script does.
const SETUP: &str = "kisa";
const STAGE: &str = "kisaStage";

/// Scrolls, and tells once the page has been drawn there: the second frame begins only after the
/// first one's drawing was handed over. Turn 0 asks to be told where to stand, which it does at the
/// start and when anything else has scrolled the page.
const SHOW: &str = "
(() => {
  const post = (turn, top) =>
    window.webkit.messageHandlers.kisaStage.postMessage([turn, top]);
  const { scrollTo } = window;
  let stands = 0;

  globalThis.kisaShow = (top, turn) => {
    // A little more, because WebKit cuts off what is not a whole pixel.
    scrollTo.call(window, { top: top + 0.01, behavior: 'instant' });
    stands = window.scrollY;
    requestAnimationFrame(() => requestAnimationFrame(() => post(turn, stands)));
  };
  window.addEventListener('scroll', (event) => {
    if (event.target === document && window.scrollY !== stands) {
      stands = window.scrollY;
      post(0, 0);
    }
  }, { capture: true, passive: true });
})();
";
/// Ends the scripts of a document.
const ARRIVED: &str = "window.webkit.messageHandlers.kisaStage.postMessage([0, 0]);";

pub struct Stage {
    view: View,
    answers: Sender<Answer>,
    filters: Rc<Filters>,
    window: gtk::OffscreenWindow,
    web: WebView,
    manager: UserContentManager,
    size: Cell<Size>,
    /// Pixels in one of GTK's, on systems that scale whole windows.
    factor: Cell<u32>,
    load: Cell<u64>,
    loads_expected: Cell<u32>,
    /// Where Kisa wants the page to stand, in pixels, and where it does.
    wanted: Cell<u32>,
    stands: Cell<u32>,
    /// Counts the times the page was asked to move. Until it answers the last one, what it draws
    /// may be from before.
    turn: Cell<u64>,
    is_moving: Cell<bool>,
    /// What each strip Kisa has looks like, as a number.
    sent: RefCell<HashMap<u32, u64>>,
    /// The rows of the page that have changed since they were last read.
    changed: Cell<Option<(u32, u32)>>,
    /// Kisa has not taken the last drawing yet.
    awaits_kisa: Cell<bool>,
    is_scheduled: Cell<bool>,
}

impl Stage {
    pub fn new(
        view: View,
        size: Size,
        filters: Rc<Filters>,
        answers: Sender<Answer>,
        is_confined: bool,
    ) -> Rc<Self> {
        let manager = UserContentManager::new();
        let web = web_view(&manager, is_confined);
        let window = gtk::OffscreenWindow::new();
        window.add(&web);
        let stage = Rc::new(Self {
            view,
            answers,
            filters,
            window,
            web,
            manager,
            size: Cell::new(Size {
                width: 0,
                height: 0,
                scale: 0.0,
            }),
            factor: Cell::new(1),
            load: Cell::new(0),
            loads_expected: Cell::new(0),
            wanted: Cell::new(0),
            stands: Cell::new(0),
            turn: Cell::new(0),
            is_moving: Cell::new(false),
            sent: RefCell::default(),
            changed: Cell::new(None),
            awaits_kisa: Cell::new(false),
            is_scheduled: Cell::new(false),
        });
        stage.resize(size);
        stage.connect();
        stage.window.show_all();
        stage
    }

    fn connect(self: &Rc<Self>) {
        let stage = Rc::downgrade(self);
        self.window.connect_damage_event(move |_, event| {
            if let Some(stage) = stage.upgrade() {
                let area = event.area();
                let factor = stage.factor.get();
                let top = area.y().max(0) as u32;
                let bottom = top + area.height().max(0) as u32;
                stage.touch(top * factor, bottom * factor);
            }
            false
        });

        let stage = Rc::downgrade(self);
        self.manager
            .connect_script_message_received(Some(SETUP), move |_, message| {
                let said = message.js_value().and_then(|value| value.to_json(0));

                if let (Some(stage), Some(said)) = (stage.upgrade(), said) {
                    stage.report(Report::Said {
                        view: stage.view,
                        message: said.to_string(),
                    });
                }
            });

        let stage = Rc::downgrade(self);
        self.manager
            .connect_script_message_received(Some(STAGE), move |_, message| {
                let said = message.js_value().and_then(|value| value.to_json(0));
                let said = said.and_then(|said| serde_json::from_str::<(u64, f64)>(&said).ok());

                if let (Some(stage), Some((turn, top))) = (stage.upgrade(), said) {
                    stage.moved(turn, top);
                }
            });

        let stage = Rc::downgrade(self);
        self.web.connect_decide_policy(move |_, decision, kind| {
            let allowed = stage
                .upgrade()
                .is_some_and(|stage| stage.allows(decision, kind));

            if allowed {
                decision.use_();
            } else {
                decision.ignore();
            }

            true
        });

        let stage = Rc::downgrade(self);
        self.web.connect_load_changed(move |_, event| {
            if let Some(stage) = stage.upgrade()
                && event == LoadEvent::Committed
            {
                stage.report(Report::Shown {
                    view: stage.view,
                    load: stage.load.get(),
                });
                // Nothing the page before drew or answers is this one's.
                stage.turn.set(stage.turn.get() + 1);
                stage.is_moving.set(true);
                stage.stands.set(0);
            }
        });

        let stage = Rc::downgrade(self);
        self.web.connect_web_process_terminated(move |_, _| {
            if let Some(stage) = stage.upgrade() {
                stage.loads_expected.set(0);
                stage.report(Report::Stopped { view: stage.view });
            }
        });

        // Links that ask for a new window were answered above, and nothing else may open one. A
        // message gets no files, no permission, no dialogs and no menu of WebKit's.
        self.web.connect_create(|_, _| None);
        self.web.connect_run_file_chooser(|_, request| {
            request.cancel();
            true
        });
        self.web.connect_permission_request(|_, request| {
            request.deny();
            true
        });
        // An image that asks for a name, a password or a certificate gets none.
        self.web.connect_authenticate(|_, request| {
            request.cancel();
            true
        });
        self.web.connect_script_dialog(|_, _| true);
        self.web.connect_print(|_, _| true);
        self.web.connect_enter_fullscreen(|_| true);
        self.web.connect_show_notification(|_, _| true);
        self.web.connect_context_menu(|_, _, _, _| true);
    }

    pub fn close(&self) {
        self.web.stop_loading();
        self.manager.remove_all_scripts();
        self.manager
            .unregister_script_message_handler_in_world(SETUP, WORLD);
        self.manager
            .unregister_script_message_handler_in_world(STAGE, WORLD);

        #[allow(unsafe_code)]
        // SAFETY: nothing uses the window after this; its `Stage` is about to be dropped.
        unsafe {
            self.window.destroy();
        }
    }

    pub fn load(self: &Rc<Self>, load: u64, html: String, script: String, images: bool) {
        self.load.set(load);
        let stage = Rc::downgrade(self);

        self.filters.with(images, move |filter| {
            let Some(stage) = stage.upgrade() else { return };

            // A later one overtook it, or nothing would keep it off the network.
            let (true, Some(filter)) = (stage.load.get() == load, filter) else {
                return;
            };

            filter.apply(&stage.manager);
            stage.manager.remove_all_scripts();
            stage.manager.add_script(&UserScript::for_world(
                &format!("{SHOW}{script}\n{ARRIVED}"),
                UserContentInjectedFrames::TopFrame,
                UserScriptInjectionTime::End,
                WORLD,
                &[],
                &[],
            ));
            stage
                .loads_expected
                .set(stage.loads_expected.get().saturating_add(1));
            // Without an address the document stays at about:blank: no origin, no files, and nothing
            // to send as a referrer.
            stage.web.load_html(&html, None);
        });
    }

    fn allows(&self, decision: &webkit2gtk::PolicyDecision, kind: PolicyDecisionType) -> bool {
        // A message comes from a string. A response means something was fetched to replace it.
        if kind == PolicyDecisionType::Response {
            return false;
        }

        let Some(mut action) = decision
            .downcast_ref::<NavigationPolicyDecision>()
            .and_then(NavigationPolicyDecisionExt::navigation_action)
        else {
            return false;
        };
        let url = action.request().and_then(|request| request.uri());
        let kind_of = action.navigation_type();
        let decided = decide(Request {
            url: url.as_deref().unwrap_or_default(),
            pressed_link: kind_of == NavigationType::LinkClicked,
            replaces_message: kind == PolicyDecisionType::NavigationAction
                && action.frame_name().is_none(),
            load_expected: self.loads_expected.get() > 0 && kind_of == NavigationType::Other,
        });

        match decided {
            Decision::Allow => {
                self.loads_expected
                    .set(self.loads_expected.get().saturating_sub(1));
                true
            }
            Decision::Report(url) => {
                self.report(Report::Pressed {
                    view: self.view,
                    url,
                });
                false
            }
            Decision::Refuse => false,
        }
    }

    pub fn resize(self: &Rc<Self>, size: Size) {
        let before = self.size.replace(size);

        if before == size || size.width == 0 || size.height == 0 {
            return;
        }

        let factor = self.web.scale_factor().max(1) as u32;
        let width = size.width.div_ceil(factor) as i32;
        let height = size.height.div_ceil(factor) as i32;
        self.factor.set(factor);
        self.web.set_size_request(width, height);
        self.window.resize(width, height);

        if before.scale != size.scale {
            self.web.set_zoom_level(size.scale / f64::from(factor));
        }

        if before.scale != size.scale || before.width != size.width {
            self.sent.borrow_mut().clear();
        }

        self.scroll();
    }

    /// Kisa keeps the strips from `top` down as far as the page is drawn, and forgets the others.
    pub fn show(self: &Rc<Self>, top: u32) {
        self.wanted.set(top);
        let strips = top / STRIP..(top + self.size.get().height).div_ceil(STRIP);
        self.sent
            .borrow_mut()
            .retain(|index, _| strips.contains(index));
        self.scroll();
    }

    /// The line that moves the page to where it is wanted. What it draws until it answers is not
    /// used.
    fn next_turn(&self) -> String {
        let turn = self.turn.get() + 1;
        self.turn.set(turn);
        self.is_moving.set(true);

        format!(
            "globalThis.kisaShow?.({}, {turn});",
            f64::from(self.wanted.get()) / self.size.get().scale
        )
    }

    fn scroll(&self) {
        self.web.evaluate_javascript(
            &self.next_turn(),
            Some(WORLD),
            None,
            gtk::gio::Cancellable::NONE,
            |_| {},
        );
    }

    fn moved(self: &Rc<Self>, turn: u64, top: f64) {
        if turn == 0 {
            return self.scroll();
        }

        if turn != self.turn.get() {
            return;
        }

        self.is_moving.set(false);
        let top = (top * self.size.get().scale).round().max(0.0) as u32;
        let wanted = self.wanted.get();
        // Where a point is no whole number of pixels, it stands as near as it can.
        self.stands.set(if top.abs_diff(wanted) <= 2 {
            wanted
        } else {
            top
        });
        self.touch(0, self.size.get().height);
    }

    fn touch(self: &Rc<Self>, from: u32, to: u32) {
        let (from, to) = match self.changed.get() {
            Some((a, b)) => (a.min(from), b.max(to)),
            None => (from, to),
        };
        self.changed.set(Some((from, to)));
        self.schedule();
    }

    pub fn next(self: &Rc<Self>) {
        self.awaits_kisa.set(false);
        self.schedule();
    }

    fn schedule(self: &Rc<Self>) {
        let waits = self.awaits_kisa.get() || self.is_moving.get() || self.changed.get().is_none();

        if waits || self.is_scheduled.replace(true) {
            return;
        }

        let stage = Rc::downgrade(self);
        // After GTK has drawn, so that several changes make one picture.
        glib::idle_add_local_once(move || {
            if let Some(stage) = stage.upgrade() {
                stage.is_scheduled.set(false);

                if !stage.awaits_kisa.get() && !stage.is_moving.get() {
                    stage.send();
                }
            }
        });
    }

    /// Sends the strips that look different from what Kisa has.
    fn send(&self) {
        let Some((from, to)) = self.changed.take() else {
            return;
        };
        let (size, stands) = (self.size.get(), self.stands.get());
        let (from, to) = (stands + from, stands + to.min(size.height));
        let bottom = stands + size.height;
        // A page that would not go as far down as it was asked to ends where its drawing does.
        let ends_here = stands < self.wanted.get() || stands == 0;
        let mut sent_any = false;

        for index in from / STRIP..to.div_ceil(STRIP) {
            let (top, end) = (index * STRIP, (index + 1) * STRIP);

            if top < stands || (end > bottom && !ends_here) {
                continue;
            }

            let Some(pixels) = self.read(top - stands, size.width) else {
                continue;
            };
            let look = look_of(&pixels);

            if self.sent.borrow_mut().insert(index, look) == Some(look) {
                continue;
            }

            sent_any = true;
            let _ = self.answers.send(Answer::Strip(Strip {
                view: self.view,
                index,
                width: size.width,
                height: STRIP,
                pixels,
            }));
        }

        if sent_any {
            self.awaits_kisa.set(true);
            self.report(Report::Drawn { view: self.view });
        }
    }

    /// The rows from `top` on, as straight red, green, blue and opacity.
    fn read(&self, top: u32, width: u32) -> Option<Vec<u8>> {
        let mut picture =
            cairo::ImageSurface::create(cairo::Format::ARgb32, width as i32, STRIP as i32).ok()?;

        {
            let context = cairo::Context::new(&picture).ok()?;
            let factor = f64::from(self.factor.get());
            context.scale(factor, factor);
            context.translate(0.0, -f64::from(top) / factor);
            self.web.draw(&context);
        }

        picture.flush();
        let stride = picture.stride() as usize;
        let data = picture.data().ok()?;
        let row = width as usize * 4;
        let mut pixels = Vec::with_capacity(row * STRIP as usize);

        for line in data.chunks_exact(stride) {
            for pixel in line[..row].as_chunks::<4>().0 {
                let value = u32::from_ne_bytes(*pixel);
                let [alpha, red, green, blue] = value.to_be_bytes();
                let straight = |channel: u8| match alpha {
                    255 => channel,
                    0 => 0,
                    _ => ((u32::from(channel) * 255 + u32::from(alpha) / 2) / u32::from(alpha))
                        .min(255) as u8,
                };
                pixels.extend_from_slice(&[straight(red), straight(green), straight(blue), alpha]);
            }
        }

        Some(pixels)
    }

    pub fn run(&self, call: u64, script: &str) {
        let (view, answers) = (self.view, self.answers.clone());

        self.web.call_async_javascript_function(
            script,
            None,
            Some(WORLD),
            None,
            gtk::gio::Cancellable::NONE,
            move |result| {
                let value = result.ok().filter(|value| value.is_string());
                let _ = answers.send(Answer::Report(Report::Result {
                    view,
                    call,
                    value: value.map(|value| ValueExt::to_str(&value).to_string()),
                }));
            },
        );
    }

    pub fn pointer(&self, pointer: Pointer) {
        let factor = f64::from(self.factor.get());
        let y = pointer.y - f64::from(self.stands.get());
        input::point(&self.web, pointer, pointer.x / factor, y / factor);
    }

    pub fn focus(&self, focused: bool) {
        input::focus(&self.web, focused);
    }

    fn report(&self, report: Report) {
        let _ = self.answers.send(Answer::Report(report));
    }
}

/// Two drawings that look the same have the same number.
fn look_of(pixels: &[u8]) -> u64 {
    pixels.as_chunks::<8>().0.iter().fold(0, |look, bytes| {
        (look ^ u64::from_ne_bytes(*bytes))
            .wrapping_mul(0x9e37_79b9_7f4a_7c15)
            .rotate_left(31)
    })
}

fn web_view(manager: &UserContentManager, is_confined: bool) -> WebView {
    // Each message gets a store of its own, in memory, so nothing one message's images leave behind
    // is there for the next.
    let store = WebsiteDataManager::new_ephemeral();

    if let Some(cookies) = store.cookie_manager() {
        cookies.set_accept_policy(CookieAcceptPolicy::Never);
    }

    let context = WebContext::with_website_data_manager(&store);
    context.set_sandbox_enabled(is_confined);
    context.set_spell_checking_enabled(false);

    for name in [SETUP, STAGE] {
        manager.register_script_message_handler_in_world(name, WORLD);
    }

    let web = WebView::builder()
        .web_context(&context)
        .user_content_manager(manager)
        .build();
    // Wherever the document has no background, Kisa's shows through.
    web.set_background_color(&gdk::RGBA::new(0.0, 0.0, 0.0, 0.0));

    if let Some(settings) = WebViewExt::settings(&web) {
        restrict(&settings);
    }

    web
}

fn restrict(settings: &webkit2gtk::Settings) {
    // The page's own scripts. Kisa's run in a world of their own all the same.
    settings.set_enable_javascript_markup(false);
    settings.set_javascript_can_open_windows_automatically(false);
    settings.set_javascript_can_access_clipboard(false);
    settings.set_allow_modal_dialogs(false);
    settings.set_allow_file_access_from_file_urls(false);
    settings.set_allow_universal_access_from_file_urls(false);
    settings.set_allow_top_navigation_to_data_urls(false);
    settings.set_enable_dns_prefetching(false);
    settings.set_enable_hyperlink_auditing(false);
    settings.set_enable_html5_database(false);
    settings.set_enable_html5_local_storage(false);
    settings.set_enable_page_cache(false);
    settings.set_enable_back_forward_navigation_gestures(false);
    settings.set_enable_developer_extras(false);
    settings.set_enable_fullscreen(false);
    settings.set_enable_media(false);
    settings.set_enable_media_stream(false);
    settings.set_enable_mediasource(false);
    settings.set_enable_webaudio(false);
    settings.set_enable_webgl(false);
    settings.set_enable_webrtc(false);
    settings.set_enable_smooth_scrolling(false);
    settings.set_media_playback_requires_user_gesture(true);
    settings.set_hardware_acceleration_policy(HardwareAccelerationPolicy::Never);
}
