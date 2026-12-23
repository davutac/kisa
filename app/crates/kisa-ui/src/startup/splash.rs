//! Shown while the backend starts, and in its place when it could not.

use super::notice::{Notice, notice};
use kisa_kit::Look;
use kisa_kit::icons::lucide::CIRCLE_ALERT;
use kisa_kit::spinner::spinner;
use kisa_kit::ui::button::{Button, Variant};
use rune::{El, LiveRegion, Tx, icon};

/// `error` is what went wrong, already worded for the user. `on_retry` starts
/// again; the host clears the error in the same step.
pub fn splash<S: 'static>(
    look: Look,
    error: Option<&str>,
    on_retry: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    let (picture, title, description, retry) = match error {
        None => (
            spinner(look, 16.0).a11y_hidden(),
            "Waking Kisa",
            "Sorting the mail before anyone notices",
            None,
        ),
        Some(error) => (
            icon(&CIRCLE_ALERT, 16.0).a11y_hidden(),
            "Startup failed",
            error,
            Some(
                Button::new("splash-retry")
                    .label("Retry")
                    .variant(Variant::Outline)
                    .on_press(on_retry)
                    .build(look),
            ),
        ),
    };
    notice(
        look,
        Notice {
            picture,
            title,
            description,
            how: LiveRegion::Polite,
        },
        retry,
    )
    .key("splash")
}
