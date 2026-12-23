//! The web view itself, with the input Rune needs taken out of it: wheel gestures the page has no
//! use for, and keys that belong to Kisa's shortcuts.

use std::cell::RefCell;
use std::rc::Rc;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSEvent, NSEventModifierFlags, NSEventPhase, NSMenu, NSMenuItem,
    NSUserInterfaceItemIdentification, NSView,
};
use objc2_core_foundation::{CGRect, CGSize};
use objc2_foundation::{NSString, ns_string};
use objc2_web_kit::{WKWebView, WKWebViewConfiguration};

use super::page::{self, await_drawing};
use crate::event::Event;
use crate::keys::{Key, PageFocus, stays_in_page};
use crate::scroll::{Gesture, Phase, Target};
use crate::state::State;

const KEY_A: u16 = 0x00;
const KEY_C: u16 = 0x08;

pub(super) struct Ivars {
    state: Rc<State>,
    gesture: RefCell<Gesture<Retained<NSEvent>>>,
    /// Keys whose press went to Rune, so that their release does too.
    forwarded_keys: RefCell<Vec<u16>>,
}

define_class!(
    // SAFETY: WKWebView may be subclassed; every override below calls through to it or stands in
    // for it completely, and the type does not implement Drop.
    #[unsafe(super(WKWebView))]
    #[thread_kind = MainThreadOnly]
    #[name = "KisaMessageWebView"]
    #[ivars = Ivars]
    pub(super) struct MessageWebView;

    impl MessageWebView {
        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, event: &NSEvent) {
            self.route_wheel(event);
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            let state = &self.ivars().state;
            let key = key_of(event);

            if stays_in_page(key, state.focus.get(), state.has_selection.get()) {
                // SAFETY: the superclass's own method, with the event AppKit passed in.
                let () = unsafe { msg_send![super(self), keyDown: event] };
                return;
            }

            if let Some(rune) = self.rune_view() {
                {
                    let mut keys = self.ivars().forwarded_keys.borrow_mut();

                    if !keys.contains(&key.code) {
                        keys.push(key.code);
                    }
                }

                rune.keyDown(event);
                state.emit(Event::KeyForwarded);
            }
        }

        #[unsafe(method(keyUp:))]
        fn key_up(&self, event: &NSEvent) {
            let code = event.keyCode();
            let went_to_rune = {
                let mut keys = self.ivars().forwarded_keys.borrow_mut();
                let position = keys.iter().position(|key| *key == code);
                position.map(|at| keys.swap_remove(at)).is_some()
            };

            match self.rune_view() {
                Some(rune) if went_to_rune => rune.keyUp(event),
                // SAFETY: as in `key_down`.
                _ => unsafe { msg_send![super(self), keyUp: event] },
            }
        }

        #[unsafe(method(setFrameSize:))]
        fn set_frame_size(&self, size: CGSize) {
            // SAFETY: as in `key_down`.
            let () = unsafe { msg_send![super(self), setFrameSize: size] };
            await_drawing(self, &self.ivars().state);
        }

        #[unsafe(method(viewDidMoveToWindow))]
        fn moved_to_window(&self) {
            // SAFETY: as in `key_down`.
            let () = unsafe { msg_send![super(self), viewDidMoveToWindow] };
            await_drawing(self, &self.ivars().state);
        }

        // Both sides track modifiers: the page for selection, Rune for shortcuts.
        #[unsafe(method(flagsChanged:))]
        fn flags_changed(&self, event: &NSEvent) {
            // SAFETY: as in `key_down`.
            let () = unsafe { msg_send![super(self), flagsChanged: event] };

            if let Some(rune) = self.rune_view() {
                rune.flagsChanged(event);
            }
        }

        // WebKit would take every Command key for itself, ask the page about it, and send it round
        // again. Copy and Select All are for the message. Everything else is left to the menu, and
        // then arrives in `keyDown:`.
        #[unsafe(method(performKeyEquivalent:))]
        fn perform_key_equivalent(&self, event: &NSEvent) -> bool {
            self.take_key_equivalent(event)
        }

        #[unsafe(method(copy:))]
        fn copy(&self, sender: Option<&AnyObject>) {
            // SAFETY: WKWebView implements the standard `copy:` action.
            let () = unsafe { msg_send![super(self), copy: sender] };
            self.ivars().state.emit(Event::Copied);
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            self.ivars().state.emit(Event::Pressed);
            // SAFETY: as in `key_down`.
            unsafe { msg_send![super(self), mouseDown: event] }
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, event: &NSEvent) {
            self.ivars().state.emit(Event::Pressed);
            // SAFETY: as in `key_down`.
            unsafe { msg_send![super(self), rightMouseDown: event] }
        }

        #[unsafe(method(otherMouseDown:))]
        fn other_mouse_down(&self, event: &NSEvent) {
            self.ivars().state.emit(Event::Pressed);
            // SAFETY: as in `key_down`.
            unsafe { msg_send![super(self), otherMouseDown: event] }
        }

        #[unsafe(method(becomeFirstResponder))]
        fn become_first_responder(&self) -> bool {
            // SAFETY: as in `key_down`.
            let accepted: bool = unsafe { msg_send![super(self), becomeFirstResponder] };

            if accepted {
                self.ivars().state.emit(Event::FocusChanged(true));
            }

            accepted
        }

        #[unsafe(method(resignFirstResponder))]
        fn resign_first_responder(&self) -> bool {
            // SAFETY: as in `key_down`.
            let accepted: bool = unsafe { msg_send![super(self), resignFirstResponder] };

            if accepted {
                self.ivars().forwarded_keys.borrow_mut().clear();
                self.ivars().state.emit(Event::FocusChanged(false));
            }

            accepted
        }

        // WebKit's menu offers to reload the message, open its links, share it and look words up
        // on the network. Kisa's has Copy and Select All, and appears only on selected text.
        #[unsafe(method(willOpenMenu:withEvent:))]
        fn will_open_menu(&self, menu: &NSMenu, _event: &NSEvent) {
            let copy = menu.itemArray().iter().find(|item| {
                item.identifier()
                    .is_some_and(|id| &*id == ns_string!("WKMenuItemIdentifierCopy"))
            });
            menu.removeAllItems();

            if let Some(copy) = copy {
                menu.addItem(&copy);
                menu.addItem(&NSMenuItem::separatorItem(self.mtm()));
                self.add_select_all(menu);
            }
        }
    }
);

impl MessageWebView {
    pub fn new(
        state: Rc<State>,
        frame: CGRect,
        configuration: &WKWebViewConfiguration,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars {
            state,
            gesture: RefCell::default(),
            forwarded_keys: RefCell::default(),
        });

        // SAFETY: WKWebView's designated initializer, with the ivars already set.
        unsafe { msg_send![super(this), initWithFrame: frame, configuration: configuration] }
    }

    fn take_key_equivalent(&self, event: &NSEvent) -> bool {
        let state = &self.ivars().state;

        if !self.is_first_responder() {
            return false;
        }

        if state.focus.get() == PageFocus::Control {
            // SAFETY: the superclass's own method, with the event AppKit passed in.
            return unsafe { msg_send![super(self), performKeyEquivalent: event] };
        }

        let key = key_of(event);
        let option = event.modifierFlags().contains(NSEventModifierFlags::Option);

        if !key.command || key.control || key.shift || option {
            return false;
        }

        match key.code {
            KEY_C if state.has_selection.get() => self.copy_selection(),
            KEY_A => self.select_all(),
            _ => return false,
        }

        true
    }

    /// Rune's own view. It reads position, deltas, phases and keys from the event itself, so an
    /// event that AppKit delivered here means the same to it.
    fn rune_view(&self) -> Option<Retained<NSView>> {
        self.window()?.contentView()
    }

    pub fn is_first_responder(&self) -> bool {
        let Some(responder) = self.window().and_then(|window| window.firstResponder()) else {
            return false;
        };
        let view: Option<&NSView> = responder.downcast_ref();

        // WebKit may give the keyboard to a private view inside this one.
        view.is_some_and(|view| view.isDescendantOf(self))
    }

    pub fn copy_selection(&self) {
        // SAFETY: the standard editing action, which takes its sender as the one argument.
        unsafe { msg_send![self, copy: Option::<&AnyObject>::None] }
    }

    pub fn select_all(&self) {
        // SAFETY: as in `copy_selection`.
        unsafe { msg_send![self, selectAll: Option::<&AnyObject>::None] }
    }

    fn add_select_all(&self, menu: &NSMenu) {
        // SAFETY: `selectAll:` is a standard action, and the target outlives the open menu.
        unsafe {
            let item = NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(self.mtm()),
                ns_string!("Select All"),
                Some(sel!(selectAll:)),
                ns_string!(""),
            );
            item.setTarget(Some(self));
            menu.addItem(&item);
        }
    }

    fn route_wheel(&self, event: &NSEvent) {
        let state = &self.ivars().state;
        let phase = phase_of(event);
        let (dx, dy) = (event.scrollingDeltaX(), event.scrollingDeltaY());
        // SAFETY: AppKit events are reference counted, and this one stays valid while retained.
        let retained = unsafe { Retained::retain(std::ptr::from_ref(event).cast_mut()) };
        let Some(retained) = retained else { return };
        let routed =
            self.ivars()
                .gesture
                .borrow_mut()
                .route(phase, (dx, dy), state.reach.get(), retained);

        if let Some((target, events)) = routed {
            let rune = self.rune_view();

            for event in events {
                match (target, &rune) {
                    (Target::Rune, Some(rune)) => rune.scrollWheel(&event),
                    (Target::Rune, None) => {}
                    // SAFETY: as in `key_down`.
                    (Target::Page, _) => unsafe {
                        let () = msg_send![super(self), scrollWheel: &*event];
                    },
                }
            }
        }

        // The list moves the message under a pointer that stays still, which WebKit does not see.
        if matches!(phase, Phase::Start | Phase::End) {
            self.probe(event);
        }
    }

    /// Asks what the content under the pointer can scroll, for the gesture that comes next.
    fn probe(&self, event: &NSEvent) {
        let at = self.convertPoint_fromView(event.locationInWindow(), None);
        let zoom = f64::from(self.ivars().state.zoom.get());
        page::evaluate(
            self,
            &NSString::from_str(&format!(
                "globalThis.kisaProbe?.({:.1}, {:.1})",
                at.x / zoom,
                at.y / zoom
            )),
        );
    }
}

fn key_of(event: &NSEvent) -> Key {
    let flags = event.modifierFlags();

    Key {
        code: event.keyCode(),
        command: flags.contains(NSEventModifierFlags::Command),
        control: flags.contains(NSEventModifierFlags::Control),
        shift: flags.contains(NSEventModifierFlags::Shift),
    }
}

fn phase_of(event: &NSEvent) -> Phase {
    if event.momentumPhase() != NSEventPhase::None {
        return Phase::Momentum;
    }

    let phase = event.phase();

    if phase == NSEventPhase::None {
        Phase::Notch
    } else if phase == NSEventPhase::MayBegin || phase == NSEventPhase::Began {
        Phase::Start
    } else if phase == NSEventPhase::Ended || phase == NSEventPhase::Cancelled {
        Phase::End
    } else {
        Phase::Move
    }
}
