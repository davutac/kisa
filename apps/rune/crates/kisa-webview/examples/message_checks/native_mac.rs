//! What the checks do behind the crate's back: find its web view in the window, send it input as
//! AppKit would, and run a web view without any protection for comparison.

use std::cell::RefCell;
use std::path::Path;
use std::sync::OnceLock;

use block2::RcBlock;
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::{AnyThread, ClassType, MainThreadMarker, MainThreadOnly, msg_send, sel};
pub use objc2_app_kit::NSEventModifierFlags as Mods;
use objc2_app_kit::{
    NSApplication, NSBitmapImageFileType, NSBitmapImageRep, NSEvent, NSEventModifierFlags,
    NSEventType, NSFloatingWindowLevel, NSMenu, NSMenuItem, NSPasteboard, NSPasteboardTypeString,
    NSUserInterfaceItemIdentification, NSView, NSWindow,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGScrollEventUnit, CGWindowImageOption, CGWindowListOption,
};
use objc2_foundation::{NSDictionary, NSError, NSString, NSURL, ns_string};
use objc2_web_kit::{
    WKContentRuleList, WKContentRuleListStore, WKWebView, WKWebViewConfiguration,
    WKWebsiteDataStore,
};

fn mtm() -> MainThreadMarker {
    MainThreadMarker::new().expect("the main thread")
}

/// Keeps the window uncovered, because neither Rune nor WebKit draws one that cannot be seen, and
/// lets the real pointer through it, which would scroll the list under the checks. Their own input
/// goes to the views directly.
pub fn keep_in_front(window: &NSWindow) {
    window.setIgnoresMouseEvents(true);
    window.setLevel(NSFloatingWindowLevel);
    window.orderFrontRegardless();
}

/// The window titled `title`. The checks never touch another.
pub fn window(title: &str) -> Retained<NSWindow> {
    NSApplication::sharedApplication(mtm())
        .windows()
        .iter()
        .find(|window| window.title().to_string() == title)
        .expect("the example's window")
}

fn find(view: &NSView) -> Option<Retained<WKWebView>> {
    view.subviews().iter().find_map(|child| {
        // An observed object is of a class AppKit derives, with a longer name.
        if child
            .class()
            .name()
            .to_string_lossy()
            .ends_with("KisaMessageWebView")
        {
            child.downcast::<WKWebView>().ok()
        } else {
            find(&child)
        }
    })
}

pub fn web_view(window: &NSWindow) -> Option<Retained<WKWebView>> {
    let content = window.contentView()?;
    find(&content)
}

/// The message's frame in window points from the window's top left corner.
pub fn message_frame(window: &NSWindow) -> [f64; 4] {
    let web = web_view(window).expect("a message on screen");
    let rect = web.convertRect_toView(web.bounds(), None);
    let top = window.frame().size.height - rect.origin.y - rect.size.height;

    [rect.origin.x, top, rect.size.width, rect.size.height]
}

/// From the window's top left corner to AppKit's window coordinates.
fn place(window: &NSWindow, x: f64, y: f64) -> CGPoint {
    CGPoint::new(x, window.frame().size.height - y)
}

/// Hands a click to the view under the pointer and gives it the keyboard, as `NSWindow` does in an
/// active app. Its own dispatch would drop the click while the user works in another app, and
/// these checks do not take the focus away from them.
pub fn click(window: &NSWindow, x: f64, y: f64) {
    let content = window.contentView().expect("content");
    let hit = content
        .hitTest(place(window, x, y))
        .unwrap_or_else(|| panic!("no view at {x}, {y}: {}", describe(window)));

    if hit.acceptsFirstResponder() {
        window.makeFirstResponder(Some(&hit));
    }

    for (kind, pressure) in [
        (NSEventType::LeftMouseDown, 1.0),
        (NSEventType::LeftMouseUp, 0.0),
    ] {
        let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            kind,
            place(window, x, y),
            NSEventModifierFlags::empty(),
            0.0,
            window.windowNumber(),
            None,
            0,
            1,
            pressure,
        );
        let event = event.expect("a mouse event");

        if kind == NSEventType::LeftMouseDown {
            hit.mouseDown(&event);
        } else {
            hit.mouseUp(&event);
        }
    }
}

/// Goes through `NSWindow`'s own dispatch, as a key does once AppKit has found the key window.
pub fn key(window: &NSWindow, characters: &str, code: u16, flags: NSEventModifierFlags) {
    for kind in [NSEventType::KeyDown, NSEventType::KeyUp] {
        let text = NSString::from_str(characters);
        let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
            kind,
            CGPoint::new(0.0, 0.0),
            flags,
            0.0,
            window.windowNumber(),
            None,
            &text,
            &text,
            false,
            code,
        )
        .expect("a key event");

        if kind == NSEventType::KeyDown
            && flags.contains(NSEventModifierFlags::Command)
            && window.performKeyEquivalent(&event)
        {
            continue;
        }

        window.sendEvent(&event);
    }
}

/// One step of a gesture as a trackpad reports it. The phases are CoreGraphics' numbers.
#[derive(Clone, Copy)]
pub struct Wheel {
    pub dx: f64,
    pub dy: f64,
    pub phase: i64,
    pub momentum: i64,
}

pub const BEGAN: i64 = 1;
pub const CHANGED: i64 = 2;
pub const ENDED: i64 = 4;
const MOMENTUM_BEGAN: i64 = 1;
const MOMENTUM_CONTINUED: i64 = 2;
const MOMENTUM_ENDED: i64 = 3;

/// A whole swipe of `steps` moves and its momentum.
pub fn swipe(dx: f64, dy: f64, steps: usize) -> Vec<Wheel> {
    let finger = |dx, dy, phase| Wheel {
        dx,
        dy,
        phase,
        momentum: 0,
    };
    let momentum = |dx, dy, momentum| Wheel {
        dx,
        dy,
        phase: 0,
        momentum,
    };
    let mut events = vec![finger(dx.signum(), dy.signum(), BEGAN)];
    events.extend(std::iter::repeat_n(finger(dx, dy, CHANGED), steps));
    events.push(finger(0.0, 0.0, ENDED));
    events.push(momentum(dx, dy, MOMENTUM_BEGAN));
    events.push(momentum(dx / 2.0, dy / 2.0, MOMENTUM_CONTINUED));
    events.push(momentum(0.0, 0.0, MOMENTUM_ENDED));
    events
}

/// Hit-tests as AppKit does and hands the event to the view found, as `NSWindow` would.
pub fn wheel(window: &NSWindow, x: f64, y: f64, wheel: Wheel) {
    let event = CGEvent::new_scroll_wheel_event2(None, CGScrollEventUnit::Pixel, 2, 0, 0, 0)
        .expect("a wheel event");
    let set = |field, value: f64| CGEvent::set_double_value_field(Some(&event), field, value);
    let set_int = |field, value: i64| CGEvent::set_integer_value_field(Some(&event), field, value);
    set_int(CGEventField::ScrollWheelEventIsContinuous, 1);
    set(CGEventField::ScrollWheelEventPointDeltaAxis1, wheel.dy);
    set(CGEventField::ScrollWheelEventPointDeltaAxis2, wheel.dx);
    set(CGEventField::ScrollWheelEventFixedPtDeltaAxis1, wheel.dy);
    set(CGEventField::ScrollWheelEventFixedPtDeltaAxis2, wheel.dx);
    set_int(CGEventField::ScrollWheelEventScrollPhase, wheel.phase);
    set_int(CGEventField::ScrollWheelEventMomentumPhase, wheel.momentum);

    // An event made here belongs to no window, so its screen position is read as a window
    // position. It is chosen to come out right as that.
    let point = place(window, x, y);
    let screen = window.screen().expect("a screen").frame().size.height;
    CGEvent::set_location(Some(&event), CGPoint::new(point.x, screen - point.y));
    let event = NSEvent::eventWithCGEvent(&event).expect("an AppKit event");
    let content = window.contentView().expect("content");
    let hit = content.hitTest(point).expect("a view under the pointer");
    hit.scrollWheel(&event);
}

pub fn is_message_under(window: &NSWindow, x: f64, y: f64) -> bool {
    let content = window.contentView().expect("content");
    let web = web_view(window).expect("a message on screen");

    content
        .hitTest(place(window, x, y))
        .is_some_and(|hit| hit.isDescendantOf(&web))
}

/// Sends every pasteboard this process asks for to one of its own, so that a copy can be checked
/// without touching the user's clipboard. WebKit writes to the clipboard from this process.
pub fn divert_pasteboards() {
    extern "C-unwind" fn named(_: &AnyClass, _: Sel, _: &AnyObject) -> *mut NSPasteboard {
        diverted()
    }

    extern "C-unwind" fn general(_: &AnyClass, _: Sel) -> *mut NSPasteboard {
        diverted()
    }

    let class = NSPasteboard::class();
    let named: extern "C-unwind" fn(&AnyClass, Sel, &AnyObject) -> *mut NSPasteboard = named;
    let general: extern "C-unwind" fn(&AnyClass, Sel) -> *mut NSPasteboard = general;
    diverted();

    // SAFETY: both replacements have the signature of the class method they stand in for, and
    // return an object that is never freed.
    unsafe {
        class
            .class_method(sel!(pasteboardWithName:))
            .expect("the class method")
            .set_implementation(std::mem::transmute::<
                extern "C-unwind" fn(&AnyClass, Sel, &AnyObject) -> *mut NSPasteboard,
                Imp,
            >(named));
        class
            .class_method(sel!(generalPasteboard))
            .expect("the class method")
            .set_implementation(std::mem::transmute::<
                extern "C-unwind" fn(&AnyClass, Sel) -> *mut NSPasteboard,
                Imp,
            >(general));
    }
}

fn diverted() -> *mut NSPasteboard {
    static PASTEBOARD: OnceLock<usize> = OnceLock::new();
    *PASTEBOARD.get_or_init(|| {
        Retained::into_raw(NSPasteboard::pasteboardWithUniqueName()).expose_provenance()
    }) as *mut NSPasteboard
}

pub fn is_diverted() -> bool {
    std::ptr::eq(&*NSPasteboard::generalPasteboard(), diverted())
}

pub fn copied_text() -> Option<String> {
    // SAFETY: the pasteboard type is a constant of AppKit.
    unsafe { NSPasteboard::generalPasteboard().stringForType(NSPasteboardTypeString) }
        .map(|text| text.to_string())
}

/// The menu left after the message has edited one like WebKit's.
pub fn context_menu(window: &NSWindow, with_selection: bool) -> Vec<String> {
    let web = web_view(window).expect("a message on screen");
    let menu = NSMenu::new(mtm());
    let mut ids = vec!["WKMenuItemIdentifierReload", "WKMenuItemIdentifierOpenLink"];

    if with_selection {
        ids.push("WKMenuItemIdentifierCopy");
    }

    for id in ids {
        let item = NSMenuItem::new(mtm());
        item.setTitle(&NSString::from_str(id));
        item.setIdentifier(Some(&NSString::from_str(id)));
        menu.addItem(&item);
    }

    let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        NSEventType::RightMouseDown,
        CGPoint::new(0.0, 0.0),
        NSEventModifierFlags::empty(),
        0.0,
        window.windowNumber(),
        None,
        0,
        1,
        1.0,
    )
    .expect("a mouse event");
    web.willOpenMenu_withEvent(&menu, &event);
    menu.itemArray()
        .iter()
        .map(|item| item.title().to_string())
        .collect()
}

/// Ends WebKit's process for this one message, as a crash would. False when this WebKit does not
/// say which process that is.
pub fn end_web_process(window: &NSWindow) -> bool {
    unsafe extern "C" {
        fn kill(process: i32, signal: i32) -> i32;
    }

    const SIGKILL: i32 = 9;
    let web = web_view(window).expect("a message on screen");

    // SAFETY: the selector is checked first; it takes nothing and gives a process id, which stays
    // valid while the view uses the process.
    unsafe {
        let known: bool = msg_send![&*web, respondsToSelector: sel!(_webProcessIdentifier)];

        if !known {
            return false;
        }

        let process: i32 = msg_send![&*web, _webProcessIdentifier];
        process > 1 && kill(process, SIGKILL) == 0
    }
}

thread_local! {
    static WATCHED: RefCell<Option<Weak<WKWebView>>> = const { RefCell::new(None) };
    static UNPROTECTED: RefCell<Vec<Retained<WKWebView>>> = const { RefCell::new(Vec::new()) };
}

pub fn watch(window: &NSWindow) {
    let web = web_view(window).expect("a message on screen");
    WATCHED.with(|cell| *cell.borrow_mut() = Some(Weak::from_retained(&web)));
}

pub fn watched_is_gone() -> bool {
    WATCHED.with(|cell| {
        cell.borrow()
            .as_ref()
            .is_some_and(|weak| weak.load().is_none())
    })
}

/// Loads `html` in a plain web view, with `rules` as its only protection. It is shown in the
/// window, because WebKit leaves media alone in a view that cannot be seen.
pub fn load_unprotected(window: &NSWindow, html: String, rules: Option<String>, directory: &Path) {
    let content = window.contentView().expect("content");
    let load = move |rules: Option<Retained<WKContentRuleList>>| {
        // SAFETY: plain construction on the main thread.
        let web = unsafe {
            let configuration = WKWebViewConfiguration::new(mtm());
            configuration.setWebsiteDataStore(&WKWebsiteDataStore::nonPersistentDataStore(mtm()));

            if let Some(rules) = rules {
                configuration
                    .userContentController()
                    .addContentRuleList(&rules);
            }

            let web = WKWebView::initWithFrame_configuration(
                WKWebView::alloc(mtm()),
                CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(600.0, 400.0)),
                &configuration,
            );
            web.loadHTMLString_baseURL(&NSString::from_str(&html), None);
            web
        };
        content.addSubview(&web);
        UNPROTECTED.with(|views| views.borrow_mut().push(web));
    };
    let Some(rules) = rules else {
        return load(None);
    };
    let load = RefCell::new(Some(load));
    let handler = RcBlock::new(move |list: *mut WKContentRuleList, _: *mut NSError| {
        // SAFETY: WebKit passes a valid list or null.
        let list = unsafe { Retained::retain(list) }.expect("the rules compile");

        if let Some(load) = load.borrow_mut().take() {
            load(Some(list));
        }
    });
    let url = NSURL::from_directory_path(directory).expect("a directory");
    // SAFETY: on the main thread.
    unsafe {
        WKContentRuleListStore::storeWithURL(Some(&url), mtm())
            .expect("a store")
            .compileContentRuleListForIdentifier_encodedContentRuleList_completionHandler(
                Some(ns_string!("checks")),
                Some(&NSString::from_str(&rules)),
                Some(&handler),
            );
    }
}

/// The same page again in the same store, to see what the first visit left behind.
pub fn reload_unprotected(html: String) {
    UNPROTECTED.with(|views| {
        let views = views.borrow();
        let web = views.last().expect("a plain web view");
        // SAFETY: on the main thread.
        unsafe { web.loadHTMLString_baseURL(&NSString::from_str(&html), None) };
    });
}

pub fn drop_unprotected() {
    for view in UNPROTECTED.with(RefCell::take) {
        view.removeFromSuperview();
    }
}

/// A picture of this one window, never of the screen.
pub fn capture(window: &NSWindow, file: &Path) {
    // Superseded by ScreenCaptureKit, which would ask to record the screen.
    #[allow(deprecated)]
    let image = objc2_core_graphics::CGWindowListCreateImage(
        CGRect::new(
            CGPoint::new(f64::INFINITY, f64::INFINITY),
            CGSize::new(0.0, 0.0),
        ),
        CGWindowListOption::OptionIncludingWindow,
        window.windowNumber() as u32,
        CGWindowImageOption::BoundsIgnoreFraming,
    );

    if let Some(image) = image {
        save(
            &NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &image),
            file,
        );
    }
}

/// The Dock tile as the app draws it.
pub fn capture_dock_tile(file: &Path) -> bool {
    let tile = NSApplication::sharedApplication(mtm()).dockTile();
    let Some(view) = tile.contentView(mtm()) else {
        return false;
    };
    let Some(image) = view.bitmapImageRepForCachingDisplayInRect(view.bounds()) else {
        return false;
    };
    view.cacheDisplayInRect_toBitmapImageRep(view.bounds(), &image);
    save(&image, file);

    true
}

fn save(image: &NSBitmapImageRep, file: &Path) {
    // SAFETY: no properties are given.
    let data = unsafe {
        image.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    };

    if let Some(data) = data {
        std::fs::write(file, data.to_vec()).expect("a picture is saved");
    }
}

pub fn has_dock_content() -> bool {
    NSApplication::sharedApplication(mtm())
        .dockTile()
        .contentView(mtm())
        .is_some()
}

pub fn has_window(title: &str) -> bool {
    NSApplication::sharedApplication(mtm())
        .windows()
        .iter()
        .any(|window| window.title().to_string() == title)
}

/// How far the sheet of the window titled `parent` sits under that window's top edge.
pub fn sheet_offset(parent: &str) -> Option<f64> {
    let parent = window(parent);
    let sheet = parent.attachedSheet()?.frame();
    let frame = parent.frame();

    Some(frame.origin.y + frame.size.height - sheet.origin.y - sheet.size.height)
}

/// The class and frame of every view in the window, for a failed check.
pub fn describe(window: &NSWindow) -> String {
    fn walk(view: &NSView, depth: usize, out: &mut String) {
        let frame = view.frame();
        out.push_str(&format!(
            "\n{}{} {:?} {:?} hidden={}",
            "  ".repeat(depth),
            view.class().name().to_string_lossy(),
            (frame.origin.x, frame.origin.y),
            (frame.size.width, frame.size.height),
            view.isHidden(),
        ));

        for child in view.subviews() {
            walk(&child, depth + 1, out);
        }
    }

    let mut out = String::new();

    if let Some(content) = window.contentView() {
        walk(&content, 0, &mut out);
    }

    out
}
