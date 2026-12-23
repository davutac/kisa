//! A progress bar over the app's icon in the Dock, drawn as Electron draws it.

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DockProgress {
    Hidden,
    /// Work of unknown length. Shown as a full bar.
    Indeterminate,
    /// From 0 to 1.
    Fraction(f32),
}

/// Shows `progress`. Call it on the main thread while the app runs. Elsewhere, and in headless
/// runs, it does nothing.
pub fn set_dock_progress(progress: DockProgress) {
    if rune::is_headless() {
        return;
    }

    #[cfg(target_os = "macos")]
    macos::set(progress);
    #[cfg(not(target_os = "macos"))]
    let _ = progress;
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod macos {
    use std::cell::{Cell, RefCell};

    use objc2::rc::Retained;
    use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
    use objc2_app_kit::{NSApplication, NSBezierPath, NSColor, NSImageView, NSRectFill, NSView};
    use objc2_core_foundation::{CGPoint, CGRect, CGSize};

    use super::DockProgress;

    const HEIGHT: f64 = 15.0;

    define_class!(
        // SAFETY: NSView may be subclassed, and the type does not implement Drop.
        #[unsafe(super(NSView))]
        #[thread_kind = MainThreadOnly]
        #[name = "KisaDockProgressBar"]
        #[ivars = Cell<f64>]
        struct Bar;

        impl Bar {
            #[unsafe(method(drawRect:))]
            fn draw(&self, _dirty: CGRect) {
                let track = inset(self.bounds(), 1.0);
                let outline = capsule(track);
                outline.setLineWidth(2.0);
                NSColor::grayColor().set();
                outline.stroke();

                let mut fill = inset(track, 2.0);
                capsule(fill).addClip();
                fill.size.width = (fill.size.width * self.ivars().get()).floor();
                NSColor::colorWithSRGBRed_green_blue_alpha(0.2, 0.6, 1.0, 1.0).set();
                NSRectFill(fill);
            }
        }
    );

    thread_local! {
        /// Kept to notice when something else has replaced the Dock tile's content.
        static BAR: RefCell<Option<(Retained<NSImageView>, Retained<Bar>)>> =
            const { RefCell::new(None) };
    }

    pub(super) fn set(progress: DockProgress) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let app = NSApplication::sharedApplication(mtm);
        let tile = app.dockTile();

        BAR.with(|cell| {
            let mut current = cell.borrow_mut();

            if progress == DockProgress::Hidden {
                // Without a view of its own the tile shows the plain icon again.
                if current.take().is_some() {
                    tile.setContentView(None);
                    tile.display();
                }

                return;
            }

            let (_, bar) = current.get_or_insert_with(|| {
                let size = tile.size();
                let icon = NSImageView::new(mtm);
                icon.setImage(app.applicationIconImage().as_deref());
                tile.setContentView(Some(&icon));
                let frame = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(size.width, HEIGHT));
                let bar = Bar::alloc(mtm).set_ivars(Cell::new(0.0));
                // SAFETY: NSView's designated initializer, with the ivars set.
                let bar: Retained<Bar> = unsafe { msg_send![super(bar), initWithFrame: frame] };
                icon.addSubview(&bar);

                (icon, bar)
            });

            bar.ivars().set(match progress {
                DockProgress::Fraction(value) if value.is_finite() => {
                    f64::from(value).clamp(0.0, 1.0)
                }
                _ => 1.0,
            });
            bar.setNeedsDisplay(true);
            tile.display();
        });
    }

    fn inset(rect: CGRect, by: f64) -> CGRect {
        CGRect::new(
            CGPoint::new(rect.origin.x + by, rect.origin.y + by),
            CGSize::new(rect.size.width - 2.0 * by, rect.size.height - 2.0 * by),
        )
    }

    fn capsule(rect: CGRect) -> Retained<NSBezierPath> {
        let radius = rect.size.height / 2.0;

        NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect, radius, radius)
    }
}
