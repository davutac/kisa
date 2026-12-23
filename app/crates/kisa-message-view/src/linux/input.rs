//! The pointer as GTK would report it, for a page that is in no window on screen.
#![allow(unsafe_code)]

use gdk::prelude::*;
use glib::translate::{IntoGlib, ToGlibPtr, from_glib_full};
use gtk::prelude::*;
use kisa_message_view::protocol::{Action, Pointer};
use webkit2gtk::WebView;

/// `x` and `y` are GTK's, within the part of the message that is drawn.
pub fn point(web: &WebView, pointer: Pointer, x: f64, y: f64) {
    let kind = match pointer.action {
        Action::Move => gdk::EventType::MotionNotify,
        Action::Press => gdk::EventType::ButtonPress,
        Action::Release => gdk::EventType::ButtonRelease,
        Action::Leave => gdk::EventType::LeaveNotify,
    };
    let Some(window) = web.window() else { return };
    let mut state = gdk::ModifierType::empty();
    state.set(gdk::ModifierType::SHIFT_MASK, pointer.shift);
    state.set(
        gdk::ModifierType::BUTTON1_MASK,
        pointer.held || pointer.action == Action::Release && pointer.button == 1,
    );
    let time = (glib::monotonic_time() / 1000) as u32;
    let device = web.display().default_seat().and_then(|seat| seat.pointer());

    // SAFETY: the event is made by GDK for this type, and only the fields that type has are
    // written. It takes over the reference to the window and gives it back when it is freed.
    unsafe {
        let event = gdk_sys::gdk_event_new(kind.into_glib());
        (*event).any.window = window.to_glib_full();
        (*event).any.send_event = 1;

        match pointer.action {
            Action::Move => {
                let motion = &mut (*event).motion;
                motion.time = time;
                (motion.x, motion.y) = (x, y);
                (motion.x_root, motion.y_root) = (x, y);
                motion.state = state.into_glib();
            }
            Action::Press | Action::Release => {
                let button = &mut (*event).button;
                button.time = time;
                (button.x, button.y) = (x, y);
                (button.x_root, button.y_root) = (x, y);
                button.button = pointer.button;
                button.state = state.into_glib();
            }
            Action::Leave => {
                let crossing = &mut (*event).crossing;
                crossing.time = time;
                (crossing.x, crossing.y) = (x, y);
                crossing.mode = gdk_sys::GDK_CROSSING_NORMAL;
                crossing.detail = gdk_sys::GDK_NOTIFY_ANCESTOR;
            }
        }

        if let Some(device) = &device {
            gdk_sys::gdk_event_set_device(event, device.to_glib_none().0);
        }

        let event: gdk::Event = from_glib_full(event);
        web.event(&event);
    }
}

pub fn focus(web: &WebView, focused: bool) {
    let Some(window) = web.window() else { return };

    if focused {
        web.grab_focus();
    }

    // SAFETY: as above.
    unsafe {
        let event = gdk_sys::gdk_event_new(gdk_sys::GDK_FOCUS_CHANGE);
        (*event).any.window = window.to_glib_full();
        (*event).focus_change.in_ = i16::from(focused);
        let event: gdk::Event = from_glib_full(event);
        web.send_focus_change(&event);
    }
}
