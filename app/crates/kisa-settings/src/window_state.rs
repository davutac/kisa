//! Where each kind of window was last, and how large.

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::file_writer::{FileWriter, to_file_json};

/// How much of a window must be on some screen, both ways, for its place to be kept.
const MIN_VISIBLE_EDGE: f64 = 100.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowKind {
    Main,
    Thread,
    AttachmentPreview,
}

impl WindowKind {
    const fn file_name(self) -> &'static str {
        match self {
            Self::Main => "window-state.json",
            Self::Thread => "thread-window-state.json",
            Self::AttachmentPreview => "attachment-preview-window-state.json",
        }
    }

    /// Width and height.
    pub const fn default_size(self) -> (f64, f64) {
        match self {
            Self::Main => (900.0, 670.0),
            Self::Thread => (760.0, 720.0),
            Self::AttachmentPreview => (920.0, 760.0),
        }
    }

    /// Width and height.
    pub const fn minimum_size(self) -> (f64, f64) {
        match self {
            Self::Main => (860.0, 560.0),
            Self::Thread | Self::AttachmentPreview => (520.0, 420.0),
        }
    }
}

/// A rectangle in the screen's points, from the top left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// The size and place are those of the window before it was maximized.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowState {
    pub height: f64,
    pub width: f64,
    /// Without a place, the window opens in the middle of the screen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<f64>,
    #[serde(default)]
    pub is_maximized: bool,
}

/// The three files.
pub struct WindowStates {
    directory: PathBuf,
    writer: FileWriter,
}

impl WindowStates {
    pub fn new(directory: PathBuf, writer: FileWriter) -> Self {
        Self { directory, writer }
    }

    /// How to open a window of this kind, given the usable area of every screen.
    pub fn read(&self, kind: WindowKind, screens: &[Bounds]) -> WindowState {
        let (width, height) = kind.default_size();

        fs::read_to_string(self.directory.join(kind.file_name()))
            .ok()
            .and_then(|contents| serde_json::from_str(&contents).ok())
            .map_or(
                WindowState {
                    height,
                    width,
                    x: None,
                    y: None,
                    is_maximized: false,
                },
                |state| fit(state, kind, screens),
            )
    }

    /// Do not call this for a minimized or full-screen window: its bounds are not where the user
    /// put it.
    pub fn save(&self, kind: WindowKind, state: &WindowState) {
        self.writer
            .write(self.directory.join(kind.file_name()), to_file_json(state));
    }
}

fn fit(state: WindowState, kind: WindowKind, screens: &[Bounds]) -> WindowState {
    let (min_width, min_height) = kind.minimum_size();
    let width = state.width.max(min_width);
    let height = state.height.max(min_height);
    let place = state.x.zip(state.y).filter(|(x, y)| {
        screens.iter().any(|screen| {
            let across = (x + width).min(screen.x + screen.width) - x.max(screen.x);
            let down = (y + height).min(screen.y + screen.height) - y.max(screen.y);

            across >= MIN_VISIBLE_EDGE && down >= MIN_VISIBLE_EDGE
        })
    });

    WindowState {
        height,
        width,
        x: place.map(|(x, _)| x),
        y: place.map(|(_, y)| y),
        is_maximized: state.is_maximized,
    }
}
