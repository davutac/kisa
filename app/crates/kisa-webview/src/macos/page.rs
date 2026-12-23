//! One live page: its configuration, loading, scripts and pictures.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{MainThreadMarker, MainThreadOnly, msg_send, sel};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
    NSColor, NSImage, NSView,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSError, NSNumber, NSObjectNSKeyValueCoding, NSString, ns_string};
use objc2_web_kit::{
    WKContentRuleList, WKContentWorld, WKCookiePolicy, WKInactiveSchedulingPolicy,
    WKSnapshotConfiguration, WKUserContentController, WKUserScript, WKUserScriptInjectionTime,
    WKWebView, WKWebViewConfiguration, WKWebsiteDataStore,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use rune::{Color, El, NativeView};

use super::delegate::Delegate;
use super::web_view::MessageWebView;
use super::{pixels, rule_lists, values};
use crate::document::{Appearance, Document, Script, ScriptError, ScriptValue};
use crate::event::{Event, Failure};
use crate::snapshot::{Area, Snapshot};
use crate::source::source;
use crate::state::{Callback, State};

/// The name scripts report under, in Kisa's world only.
const HANDLER: &str = "kisa";
/// The height a message is laid out in before it has told its own.
const FIRST_HEIGHT: f64 = 96.0;

pub(crate) struct Page {
    web: Retained<MessageWebView>,
    /// WebKit keeps its delegates weakly.
    _delegate: Retained<Delegate>,
    state: Rc<State>,
    slot: NativeView,
    /// What a page without a background of its own lies on, as sRGB.
    backdrop: Cell<Option<[f32; 4]>>,
    installed_rules: Rc<RefCell<Option<Retained<WKContentRuleList>>>>,
}

impl Page {
    /// `None` off the main thread, where AppKit cannot be used.
    pub fn new(width: f32, callback: Callback) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let state = State::new(callback);
        let delegate = Delegate::new(Rc::clone(&state), mtm);
        let frame = CGRect::new(
            CGPoint::new(0.0, 0.0),
            CGSize::new(f64::from(width.max(1.0)), FIRST_HEIGHT),
        );
        let configuration = configuration(&delegate, mtm);
        let web = MessageWebView::new(Rc::clone(&state), frame, &configuration, mtm);

        delegate.attach(&Retained::into_super(web.clone()));
        make_transparent(&web);
        draw_visible_part_only(&web);
        // Files dropped on a message belong to Rune, which may attach them to a draft.
        web.unregisterDraggedTypes();
        // SAFETY: plain property access on the main thread.
        unsafe {
            web.setAllowsLinkPreview(false);
            web.setAllowsMagnification(false);
            web.setAllowsBackForwardNavigationGestures(false);
        }

        Some(Self {
            web,
            _delegate: delegate,
            state,
            slot: NativeView::new(),
            backdrop: Cell::new(None),
            installed_rules: Rc::default(),
        })
    }

    pub fn load(&self, document: Document) {
        let images = document.images;
        let state = &self.state;
        let load = state.take(document);

        let web = self.web.clone();
        let state = Rc::clone(state);
        let installed = Rc::clone(&self.installed_rules);

        rule_lists::with(images, self.web.mtm(), move |rules| {
            if state.load.get() != load {
                return;
            }

            let Some(rules) = rules else {
                return state.emit(Event::Failed(Failure::RulesUnavailable));
            };

            install_rules(&web, &rules, &installed);
            show(&web, &state);
        });
    }

    /// Rune cuts a hole into `host` that shows the web view under its canvas.
    pub fn element(&self, host: El) -> El {
        self.mount();
        host.native_view_under(&self.slot)
    }

    /// Puts the web view into its slot, at the size it already has. The slot resizes what it
    /// holds, and it has no size before Rune first places it.
    fn mount(&self) {
        // SAFETY: `superview` is nil or a live view, on the main thread.
        if unsafe { self.web.superview() }.is_some() {
            return;
        }

        self.with_container(|container| {
            container.setFrameSize(self.web.frame().size);
            container.addSubview(&self.web);
        });
    }

    fn with_container(&self, act: impl FnOnce(&NSView)) {
        let Ok(handle) = self.slot.window_handle() else {
            return;
        };

        if let RawWindowHandle::AppKit(handle) = handle.as_raw() {
            // SAFETY: Rune hands out its live container view, which the slot keeps alive.
            act(unsafe { handle.ns_view.cast::<NSView>().as_ref() });
        }
    }

    pub fn set_backdrop(&self, color: Color) {
        let [red, green, blue] = [color.r, color.g, color.b].map(srgb);
        let color = [red, green, blue, color.a];

        if self.backdrop.replace(Some(color)) == Some(color) {
            return;
        }

        self.with_container(|container| {
            let [red, green, blue, alpha] = color.map(f64::from);
            let color = NSColor::colorWithSRGBRed_green_blue_alpha(red, green, blue, alpha);
            container.setWantsLayer(true);
            // SAFETY: `layer` is nil or a live CALayer, which retains the colour it is given.
            unsafe {
                let layer: Option<Retained<AnyObject>> = msg_send![container, layer];
                if let Some(layer) = layer {
                    let color = color.CGColor();
                    let () = msg_send![&*layer, setBackgroundColor: &*color];
                }
            }
        });
    }

    pub fn run(
        &self,
        script: &Script,
        arguments: &[(&str, ScriptValue)],
        done: impl FnOnce(Result<ScriptValue, ScriptError>) + 'static,
    ) {
        let name = script.name;
        let done = RefCell::new(Some(done));
        let handler = RcBlock::new(move |value: *mut AnyObject, error: *mut NSError| {
            // SAFETY: WebKit passes a valid object or null.
            let value = unsafe { value.as_ref() };
            let result = match value {
                _ if !error.is_null() => Err(ScriptError::Failed(name)),
                None => Ok(ScriptValue::Null),
                Some(value) => values::from_object(value).ok_or(ScriptError::Failed(name)),
            };

            if let Some(done) = done.borrow_mut().take() {
                done(result);
            }
        });

        // SAFETY: on the main thread; the arguments are the plain types WebKit accepts.
        unsafe {
            self.web
                .callAsyncJavaScript_arguments_inFrame_inContentWorld_completionHandler(
                    &NSString::from_str(&script.body),
                    Some(&values::arguments(arguments)),
                    None,
                    &WKContentWorld::defaultClientWorld(self.web.mtm()),
                    Some(&handler),
                );
        }
    }

    pub fn snapshot(&self, area: Area, done: impl FnOnce(Option<Snapshot>) + 'static) {
        let bounds = self.web.bounds();
        let zoom = f64::from(self.state.zoom.get());
        let area = match area {
            Area::Visible if self.web.window().is_some() => self.web.visibleRect(),
            Area::Visible => bounds,
            Area::Rect([x, y, width, height]) => intersect(
                bounds,
                CGRect::new(
                    CGPoint::new(f64::from(x) * zoom, f64::from(y) * zoom),
                    CGSize::new(f64::from(width) * zoom, f64::from(height) * zoom),
                ),
            ),
        };

        if area.size.width < 1.0 || area.size.height < 1.0 {
            return done(None);
        }

        let shown = CGRect::new(
            CGPoint::new(area.origin.x / zoom, area.origin.y / zoom),
            CGSize::new(area.size.width / zoom, area.size.height / zoom),
        );
        let done = RefCell::new(Some(done));
        let handler = RcBlock::new(move |image: *mut NSImage, _: *mut NSError| {
            // SAFETY: WebKit passes a valid image or null.
            let snapshot = unsafe { image.as_ref() }.and_then(|image| pixels::read(image, shown));

            if let Some(done) = done.borrow_mut().take() {
                done(snapshot);
            }
        });

        // SAFETY: on the main thread, with a configuration made just now.
        unsafe {
            let configuration = WKSnapshotConfiguration::new(self.web.mtm());
            configuration.setRect(area);
            configuration.setAfterScreenUpdates(false);
            self.web
                .takeSnapshotWithConfiguration_completionHandler(Some(&configuration), &handler);
        }
    }

    pub fn set_appearance(&self, appearance: Appearance) {
        // SAFETY: AppKit's appearance names are constants.
        let name = unsafe {
            match appearance {
                Appearance::Light => NSAppearanceNameAqua,
                Appearance::Dark => NSAppearanceNameDarkAqua,
            }
        };
        self.web
            .setAppearance(NSAppearance::appearanceNamed(name).as_deref());
    }

    pub fn set_zoom(&self, zoom: f32) {
        let before = self.state.zoom.replace(zoom);
        if before == zoom {
            return;
        }
        // Rune gives a view on screen its size. One that is not yet must be measured at the width
        // it will get.
        // SAFETY: `superview` is nil or a live view, on the main thread.
        if unsafe { self.web.superview() }.is_none() {
            let mut size = self.web.frame().size;
            size.width *= f64::from(zoom / before);
            self.web.setFrameSize(size);
        }
        // SAFETY: plain property access on the main thread.
        unsafe { self.web.setPageZoom(f64::from(zoom)) };
    }

    pub fn copy(&self) {
        self.web.copy_selection();
    }

    pub fn select_all(&self) {
        self.web.select_all();
    }

    pub fn has_focus(&self) -> bool {
        self.web.is_first_responder()
    }

    pub fn release_focus(&self) {
        if self.has_focus()
            && let Some(window) = self.web.window()
        {
            let view = window.contentView();
            window.makeFirstResponder(view.as_deref().map(|view| &**view));
        }
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        self.release_focus();
        self.state.close();

        // SAFETY: on the main thread: `Page` holds main-thread objects, so it is not `Send`.
        unsafe {
            self.web.stopLoading();
            self.web.setNavigationDelegate(None);
            self.web.setUIDelegate(None);
            let controller = self.web.configuration().userContentController();
            controller.removeAllScriptMessageHandlers();
            controller.removeAllUserScripts();
        }

        self.web.removeFromSuperview();
    }
}

fn configuration(delegate: &Delegate, mtm: MainThreadMarker) -> Retained<WKWebViewConfiguration> {
    // SAFETY: plain construction and property access on the main thread.
    unsafe {
        let configuration = WKWebViewConfiguration::new(mtm);
        // Each message gets a store of its own, in memory, so nothing one message's images leave
        // behind is there for the next.
        let store = WKWebsiteDataStore::nonPersistentDataStore(mtm);
        store
            .httpCookieStore()
            .setCookiePolicy_completionHandler(WKCookiePolicy::Disallow, None);
        configuration.setWebsiteDataStore(&store);
        configuration.setSuppressesIncrementalRendering(false);
        configuration.setAllowsAirPlayForMediaPlayback(false);
        configuration
            .defaultWebpagePreferences()
            .setAllowsContentJavaScript(false);

        let preferences = configuration.preferences();
        preferences.setJavaScriptCanOpenWindowsAutomatically(false);
        // The warning asks a service about addresses, and a message never navigates to one.
        preferences.setFraudulentWebsiteWarningEnabled(false);
        preferences.setElementFullscreenEnabled(false);
        preferences.setTabFocusesLinks(true);
        // A message is measured before it is put on screen, so its page may not be put to sleep.
        preferences.setInactiveSchedulingPolicy(WKInactiveSchedulingPolicy::Throttle);

        let controller = WKUserContentController::new(mtm);
        controller.addScriptMessageHandler_contentWorld_name(
            ProtocolObject::from_ref(delegate),
            &WKContentWorld::defaultClientWorld(mtm),
            &NSString::from_str(HANDLER),
        );
        configuration.setUserContentController(&controller);

        configuration
    }
}

/// Lets the card behind the message show through wherever the document has no background. WebKit
/// has no public switch for this on the Mac; without the key the message sits on white.
fn make_transparent(web: &MessageWebView) {
    if values::responds(web, sel!(_setDrawsBackground:)) {
        // SAFETY: the check above shows that WebKit has the key this name stands for.
        unsafe {
            web.setValue_forKey(
                Some(&NSNumber::new_bool(false)),
                ns_string!("drawsBackground"),
            );
        }
    }
}

/// The view is as tall as its message, and WebKit would keep all of it drawn: over 500 MB for a
/// long newsletter. The switch is private; without it messages only cost more memory.
fn draw_visible_part_only(web: &MessageWebView) {
    if values::responds(web, sel!(_setClipsToVisibleRect:)) {
        // SAFETY: the check above shows that the setter exists, and it takes a BOOL.
        unsafe { msg_send![web, _setClipsToVisibleRect: true] }
    }
}

/// Asks WebKit to say when the message is on screen, if it is ready and has the height it wants. It
/// draws in a process of its own, some frames after it was given a size.
pub(super) fn await_drawing(web: &WKWebView, state: &Rc<State>) {
    let height = web.frame().size.height;
    let is_due = state
        .awaits_drawing()
        .is_some_and(|wanted| (height - f64::from(wanted * state.zoom.get())).abs() < 2.0);
    if !is_due || web.window().is_none() {
        return;
    }

    let (state, load) = (Rc::clone(state), state.load.get());
    let handler = RcBlock::new(move |_: *mut NSImage, _: *mut NSError| {
        if state.load.get() == load {
            state.drawn();
        }
    });

    // The picture is of no use. That it waits for the next drawing is.
    // SAFETY: on the main thread, with a configuration made just now.
    unsafe {
        let configuration = WKSnapshotConfiguration::new(web.mtm());
        configuration.setRect(CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(1.0, 1.0)));
        configuration.setAfterScreenUpdates(true);
        web.takeSnapshotWithConfiguration_completionHandler(Some(&configuration), &handler);
    }
}

/// The new list goes in before the old one comes out, so there is no moment without one.
fn install_rules(
    web: &MessageWebView,
    rules: &Retained<WKContentRuleList>,
    installed: &RefCell<Option<Retained<WKContentRuleList>>>,
) {
    let previous = installed.replace(Some(rules.clone()));

    // SAFETY: plain calls on the main thread.
    unsafe {
        let controller = web.configuration().userContentController();

        match previous {
            Some(previous) if previous == *rules => {}
            Some(previous) => {
                controller.addContentRuleList(rules);
                controller.removeContentRuleList(&previous);
            }
            None => controller.addContentRuleList(rules),
        }
    }
}

/// Hands the state's document to WebKit. The rules must be installed already.
pub(super) fn show(web: &WKWebView, state: &State) {
    let document = state.document.borrow().clone();
    let Some(document) = document else { return };

    // SAFETY: plain calls on the main thread. A nil base leaves the document at about:blank, with
    // no origin, no file access and no address to send as a referrer.
    unsafe {
        let controller = web.configuration().userContentController();
        controller.removeAllUserScripts();
        controller.addUserScript(&user_script(&source(&document.scripts), web.mtm()));
        state.loads_expected.set(state.loads_expected.get() + 1);
        web.loadHTMLString_baseURL(&NSString::from_str(&document.html), None);
    }
}

fn user_script(source: &str, mtm: MainThreadMarker) -> Retained<WKUserScript> {
    // SAFETY: the designated initializer, on the main thread.
    unsafe {
        WKUserScript::initWithSource_injectionTime_forMainFrameOnly_inContentWorld(
            WKUserScript::alloc(mtm),
            &NSString::from_str(source),
            WKUserScriptInjectionTime::AtDocumentEnd,
            true,
            &WKContentWorld::defaultClientWorld(mtm),
        )
    }
}

/// Runs a line of Kisa's own that has no result.
pub(super) fn evaluate(web: &WKWebView, source: &NSString) {
    // SAFETY: on the main thread.
    unsafe {
        web.evaluateJavaScript_inFrame_inContentWorld_completionHandler(
            source,
            None,
            &WKContentWorld::defaultClientWorld(web.mtm()),
            None,
        );
    }
}

/// Rune's colours are linear; AppKit is given sRGB.
fn srgb(linear: f32) -> f32 {
    if linear <= 0.003_130_8 {
        linear * 12.92
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    }
}

fn intersect(a: CGRect, b: CGRect) -> CGRect {
    let left = a.origin.x.max(b.origin.x);
    let top = a.origin.y.max(b.origin.y);
    let right = (a.origin.x + a.size.width).min(b.origin.x + b.size.width);
    let bottom = (a.origin.y + a.size.height).min(b.origin.y + b.size.height);

    CGRect::new(
        CGPoint::new(left, top),
        CGSize::new((right - left).max(0.0), (bottom - top).max(0.0)),
    )
}
