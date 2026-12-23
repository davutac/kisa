//! Add account and Sign in again.
//!
//! One surface over one `AccountSetupService`: a macOS sheet of its own
//! ([`Presentation::Sheet`]), a window with a title strip, or a panel in the
//! main window. The password lives in the [`AccountSetup`]'s `SecretInput` and
//! nowhere else; submitting moves it out once, wiping the field. The state has
//! no `Debug` and is never cloned, so do not wrap it in something that is.
//!
//! - [`form`]: what is asked, what is wrong with it, what is sent
//! - [`setup`]: the state and its changes
//! - [`provider_step`], [`details_step`]: the two pages, both in [`frame`]

mod details_step;
mod fields;
mod form;
mod frame;
mod provider_step;
mod server_fields;
mod setup;

#[cfg(test)]
mod tests;

pub use frame::Presentation;
pub use setup::{AccountSetup, Change, Post};

use kisa_kit::Look;
use kisa_kit::ui::button::{Button, Size, Variant};
use rune::{El, Key, Tx};
use std::rc::Rc;

/// The size it was designed at, as a sheet, a window or a panel.
pub const SIZE: (f32, f32) = (440.0, 600.0);

/// What the host does once the surface is done with.
type Leaves<S> = dyn Fn(&mut S, &mut Tx);

/// What the pages need of the host, whatever its state is.
pub(crate) struct Host<S> {
    lens: Rc<dyn Fn(&mut S) -> &mut AccountSetup>,
    on_close: Rc<Leaves<S>>,
}

impl<S> Clone for Host<S> {
    fn clone(&self) -> Self {
        Self {
            lens: Rc::clone(&self.lens),
            on_close: Rc::clone(&self.on_close),
        }
    }
}

impl<S: 'static> Host<S> {
    /// A handler that only changes the setup.
    fn act(
        &self,
        change: impl Fn(&mut AccountSetup, &mut Tx) + 'static,
    ) -> impl Fn(&mut S, &mut Tx) + 'static {
        let lens = Rc::clone(&self.lens);
        move |s: &mut S, tx: &mut Tx| change(lens(s), tx)
    }

    fn leave(&self, s: &mut S, tx: &mut Tx) {
        (self.lens)(s).leave();
        (self.on_close)(s, tx);
    }

    /// Cancel's handler: it closes the surface, or stops the browser sign-in.
    fn cancel(&self) -> impl Fn(&mut S, &mut Tx) + 'static {
        let host = self.clone();
        move |s: &mut S, tx: &mut Tx| {
            if (host.lens)(s).cancel() {
                (host.on_close)(s, tx);
            }
        }
    }
}

fn cancel_button<S: 'static>(look: Look, host: &Host<S>) -> El {
    Button::new("account-cancel")
        .variant(Variant::Secondary)
        .size(Size::Lg)
        .label("Cancel")
        .on_press(host.cancel())
        .build(look)
}

/// Fills the space it is given. The service has been told by the time
/// `on_close` runs; the host only takes the surface down and drops the state.
/// Escape works while the focus is in here; a host that owns the whole window
/// also calls [`AccountSetup::leave`] for an Escape with the focus nowhere.
/// Lists that open go into `layer`, which belongs in the same window's overlays.
pub fn view<S: 'static>(
    state: &AccountSetup,
    lens: impl Fn(&mut S) -> &mut AccountSetup + 'static,
    look: Look,
    presentation: Presentation,
    on_close: impl Fn(&mut S, &mut Tx) + 'static,
    layer: &mut Vec<El>,
) -> El {
    // 440 wide, whatever window it is drawn in.
    let look = Look { md: false, ..look };
    let host = Host {
        lens: Rc::new(lens),
        on_close: Rc::new(on_close),
    };
    let step = match state.provider {
        None => provider_step::view(state, &host, look, presentation),
        Some(provider) => details_step::view(state, provider, &host, look, presentation, layer),
    };

    // An open list takes its own Escape.
    let list_open = state.imap_security.is_open() || state.smtp_security.is_open();
    frame::surface(look, presentation, step).on_key_preview(move |s: &mut S, event, tx| {
        if event.key != Key::Escape || list_open {
            return false;
        }
        host.leave(s, tx);
        true
    })
}
