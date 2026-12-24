//! A window shown as a sheet of another. Rune opens windows but has no parent relation for them
//! on the Mac, so the app opens both with Rune and joins them here.

use std::fmt;

use raw_window_handle::WindowHandle;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetError {
    /// Not a Mac, a headless run, or not on the main thread.
    Unsupported,
    /// One of the windows is closed.
    NoWindow,
    /// The parent shows another sheet, or the window is a sheet already.
    Busy,
}

impl fmt::Display for SheetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unsupported => "sheets are not available here",
            Self::NoWindow => "the window is closed",
            Self::Busy => "a sheet is already shown",
        })
    }
}

impl std::error::Error for SheetError {}

/// Attaches `sheet` to `parent`, sliding out `below` points under the parent's top edge. The
/// parent takes no input until [`end_sheet`]. AppKit has the last word on the place: macOS 27
/// leaves at least 60 points above a sheet.
///
/// Get the handles from Rune's `WindowHandle::with_raw_handle`.
pub fn present_sheet(
    parent: WindowHandle<'_>,
    sheet: WindowHandle<'_>,
    below: f32,
) -> Result<(), SheetError> {
    if rune::is_headless() {
        return Err(SheetError::Unsupported);
    }

    #[cfg(target_os = "macos")]
    {
        macos::present(parent, sheet, below)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (parent, sheet, below);
        Err(SheetError::Unsupported)
    }
}

/// Slides the sheet away. Call it before Rune closes the window: AppKit leaves the parent without
/// input when a sheet is closed under it.
pub fn end_sheet(sheet: WindowHandle<'_>) -> Result<(), SheetError> {
    if rune::is_headless() {
        return Err(SheetError::Unsupported);
    }

    #[cfg(target_os = "macos")]
    {
        macos::end(sheet)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = sheet;
        Err(SheetError::Unsupported)
    }
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod macos {
    use std::cell::RefCell;
    use std::collections::HashMap;

    use objc2::ffi;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
    use objc2::{MainThreadMarker, msg_send, sel};
    use objc2_app_kit::{NSView, NSWindow};
    use objc2_core_foundation::CGRect;
    use raw_window_handle::{RawWindowHandle, WindowHandle};

    use super::SheetError;

    thread_local! {
        /// How far under its top edge each parent, by window number, shows its sheet.
        static OFFSETS: RefCell<HashMap<isize, f64>> = RefCell::new(HashMap::new());
    }

    pub(super) fn present(
        parent: WindowHandle<'_>,
        sheet: WindowHandle<'_>,
        below: f32,
    ) -> Result<(), SheetError> {
        MainThreadMarker::new().ok_or(SheetError::Unsupported)?;
        let parent = window(parent)?;
        let sheet = window(sheet)?;

        if parent.attachedSheet().is_some() || sheet.sheetParent().is_some() || parent == sheet {
            return Err(SheetError::Busy);
        }

        position_through_delegate(&parent);
        OFFSETS.with(|offsets| {
            offsets
                .borrow_mut()
                .insert(parent.windowNumber(), f64::from(below));
        });
        // A window already on screen would jump into place instead of sliding out.
        sheet.orderOut(None);
        parent.beginSheet_completionHandler(&sheet, None);

        Ok(())
    }

    pub(super) fn end(sheet: WindowHandle<'_>) -> Result<(), SheetError> {
        MainThreadMarker::new().ok_or(SheetError::Unsupported)?;
        let sheet = window(sheet)?;
        let parent = sheet.sheetParent().ok_or(SheetError::NoWindow)?;
        parent.endSheet(&sheet);
        sheet.orderOut(None);
        OFFSETS.with(|offsets| offsets.borrow_mut().remove(&parent.windowNumber()));

        Ok(())
    }

    fn window(handle: WindowHandle<'_>) -> Result<Retained<NSWindow>, SheetError> {
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
            return Err(SheetError::Unsupported);
        };
        // SAFETY: the borrowed handle keeps the view alive for this call, on the main thread.
        let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };

        view.window().ok_or(SheetError::NoWindow)
    }

    /// AppKit asks the parent's delegate where a sheet goes. That is Rune's object, which does not
    /// answer, so the answer is added to its class. A class that has one already is left alone.
    fn position_through_delegate(parent: &NSWindow) {
        type Position =
            extern "C-unwind" fn(&AnyObject, Sel, &NSWindow, &NSWindow, CGRect) -> CGRect;

        let Some(delegate) = parent.delegate() else {
            return;
        };
        let delegate: &AnyObject = (*delegate).as_ref();
        let class: *const AnyClass = delegate.class();
        // SAFETY: the function has the signature the type string and AppKit's protocol give, and
        // `class_addMethod` only adds a method the class itself does not define.
        unsafe {
            let position = std::mem::transmute::<Position, Imp>(position);
            ffi::class_addMethod(
                class.cast_mut(),
                sel!(window:willPositionSheet:usingRect:),
                position,
                c"{CGRect={CGPoint=dd}{CGSize=dd}}@:@@{CGRect={CGPoint=dd}{CGSize=dd}}".as_ptr(),
            );
            // The window looked up what its delegate answers when it was set.
            let () = msg_send![parent, setDelegate: delegate];
        }
    }

    extern "C-unwind" fn position(
        _delegate: &AnyObject,
        _selector: Sel,
        parent: &NSWindow,
        _sheet: &NSWindow,
        mut rect: CGRect,
    ) -> CGRect {
        let below = OFFSETS.with(|offsets| {
            offsets
                .borrow()
                .get(&parent.windowNumber())
                .copied()
                .unwrap_or(0.0)
        });
        rect.origin.y = parent.frame().size.height - below;
        rect
    }
}
