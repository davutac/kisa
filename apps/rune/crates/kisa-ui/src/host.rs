//! What the app around the windows does for them.

use rune::WindowPlacement;

/// The windows whose place on the screen is remembered, each kind for itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placed {
    Main,
    Conversation,
    Preview,
}

/// The app's part in the life of its windows. Scenes and tests have none.
pub trait Host {
    /// Where a window about to open was last.
    fn last_place(&self, _kind: Placed) -> Option<WindowPlacement> {
        None
    }

    /// A window was moved or resized.
    fn placed(&self, _kind: Placed, _at: WindowPlacement) {}

    /// A window beside the main one opened or closed. `any_open` says whether one is left.
    fn windows_changed(&self, _any_open: bool) {}

    /// The user came to one of the windows.
    fn focused(&self) {}
}

/// No app around the windows.
pub struct NoHost;

impl Host for NoHost {}
