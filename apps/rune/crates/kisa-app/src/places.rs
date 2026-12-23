//! Where the windows were, and what follows from windows opening and closing.

use std::cell::RefCell;

use kisa_settings::{Bounds, WindowKind, WindowState, WindowStates};
use kisa_ui::host::{Host, Placed};
use rune::WindowPlacement;

use crate::running::running;

/// Rune itself drops a place that no screen shows any more.
const ANYWHERE: Bounds = Bounds {
    x: -1e6,
    y: -1e6,
    width: 2e6,
    height: 2e6,
};

pub struct Places {
    states: WindowStates,
    /// What each kind of window goes back to when it is no longer maximized.
    restored: RefCell<[Option<WindowState>; 3]>,
}

impl Places {
    pub fn new(states: WindowStates) -> Self {
        Self {
            states,
            restored: RefCell::default(),
        }
    }

    pub fn read(&self, kind: Placed) -> Option<WindowPlacement> {
        let state = self.states.read(settings_kind(kind), &[ANYWHERE]);
        let position = state.x.zip(state.y)?;
        self.restored.borrow_mut()[kind as usize] = Some(state);

        // In points, which is what a scale of 1 makes of physical pixels.
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        Some(WindowPlacement {
            position: (position.0.round() as i32, position.1.round() as i32),
            content_position: (position.0.round() as i32, position.1.round() as i32),
            content_size: (state.width.round() as u32, state.height.round() as u32),
            scale: 1.0,
            maximized: state.is_maximized,
            ..WindowPlacement::default()
        })
    }
}

impl Host for Places {
    fn last_place(&self, kind: Placed) -> Option<WindowPlacement> {
        self.read(kind)
    }

    fn placed(&self, kind: Placed, at: WindowPlacement) {
        if at.minimized || at.full_screen || at.scale <= 0.0 {
            return;
        }

        let restored = &mut self.restored.borrow_mut()[kind as usize];
        let state = if at.maximized {
            let Some(before) = *restored else {
                return;
            };
            WindowState {
                is_maximized: true,
                ..before
            }
        } else {
            WindowState {
                height: f64::from(at.content_size.1) / at.scale,
                width: f64::from(at.content_size.0) / at.scale,
                x: Some(f64::from(at.position.0) / at.scale),
                y: Some(f64::from(at.position.1) / at.scale),
                is_maximized: false,
            }
        };

        *restored = Some(state);
        self.states.save(settings_kind(kind), &state);
    }

    fn windows_changed(&self, any_open: bool) {
        running().beside_changed(any_open);
    }

    fn focused(&self) {
        running().kisa.focused();
    }
}

const fn settings_kind(kind: Placed) -> WindowKind {
    match kind {
        Placed::Main => WindowKind::Main,
        Placed::Conversation => WindowKind::Thread,
        Placed::Preview => WindowKind::AttachmentPreview,
    }
}
