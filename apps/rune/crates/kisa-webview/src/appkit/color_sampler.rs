//! The system's magnifying glass for picking a colour anywhere on screen.

/// Shows the magnifying glass and calls `done` on the main thread with the picked colour as sRGB
/// bytes, or with `None` when the user pressed Escape. Call it on the main thread. Elsewhere, and
/// in headless runs, `done` gets `None` at once.
///
/// macOS draws the magnified screen itself, so the app needs no permission to record it.
pub fn sample_color(done: impl FnOnce(Option<[u8; 3]>) + 'static) {
    if rune::is_headless() {
        return done(None);
    }

    #[cfg(target_os = "macos")]
    macos::sample(done);
    #[cfg(not(target_os = "macos"))]
    done(None);
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod macos {
    use std::cell::RefCell;

    use block2::RcBlock;
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSColor, NSColorSampler, NSColorSpace};

    pub(super) fn sample(done: impl FnOnce(Option<[u8; 3]>) + 'static) {
        if MainThreadMarker::new().is_none() {
            return done(None);
        }

        let sampler = NSColorSampler::new();
        // The block holds the sampler until a colour is picked, and then lets both go.
        let pending = RefCell::new(Some((done, sampler.clone())));
        let handler = RcBlock::new(move |color: *mut NSColor| {
            // SAFETY: AppKit passes a valid colour or null.
            let color = unsafe { color.as_ref() }.and_then(to_srgb);
            let taken = pending.borrow_mut().take();

            if let Some((done, _sampler)) = taken {
                done(color);
            }
        });

        // SAFETY: on the main thread; AppKit copies the block.
        unsafe { sampler.showSamplerWithSelectionHandler(&handler) };
    }

    fn to_srgb(color: &NSColor) -> Option<[u8; 3]> {
        let color = color.colorUsingColorSpace(&NSColorSpace::sRGBColorSpace())?;
        let byte = |value: f64| (value.clamp(0.0, 1.0) * 255.0).round() as u8;

        Some([
            byte(color.redComponent()),
            byte(color.greenComponent()),
            byte(color.blueComponent()),
        ])
    }
}
