//! A still picture of a message.
//!
//! A web view cannot take part in a fade, a scale or a blur, and it disappears at once when its
//! element leaves the tree. The picture stands in for it. It shows the message, so it is kept in
//! memory only.

use std::fmt;

use rune::{El, Pixels, el};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Area {
    /// What the reader can see: the part of the message not scrolled out of its window.
    Visible,
    /// `[x, y, width, height]` in points from the message's top left corner.
    Rect([f32; 4]),
}

/// The part of a message to picture, as `[left, top, right, bottom]` in pixels. `None` when it is
/// empty.
#[cfg(not(target_os = "macos"))]
pub(crate) fn region(
    area: Area,
    [width, height]: [f32; 2],
    // Where the message begins in its window, and how high that is.
    (top_in_window, window_height): (f32, f32),
    scale: f32,
) -> Option<[u32; 4]> {
    let [left, top, wide, high] = match area {
        Area::Visible => [
            0.0,
            (-top_in_window).max(0.0),
            width,
            window_height - top_in_window.max(0.0),
        ],
        Area::Rect(rect) => rect,
    };
    let pixels = |points: f32| (points * scale).round().max(0.0) as u32;
    let (left, top) = (pixels(left.max(0.0)), pixels(top.max(0.0)));
    let right = (left + pixels(wide)).min(pixels(width));
    let bottom = (top + pixels(high)).min(pixels(height));

    (right > left && bottom > top).then_some([left, top, right, bottom])
}

#[derive(Clone)]
pub struct Snapshot {
    rect: [f32; 4],
    size: [u32; 2],
    pixels: Pixels,
}

impl Snapshot {
    /// Of a [`region`].
    #[cfg(not(target_os = "macos"))]
    pub(crate) fn of([left, top, right, bottom]: [u32; 4], scale: f32, rgba: Vec<u8>) -> Self {
        let points = |pixels: u32| pixels as f32 / scale;

        Self::new(
            [
                points(left),
                points(top),
                points(right - left),
                points(bottom - top),
            ],
            [right - left, bottom - top],
            rgba,
        )
    }

    pub(crate) fn new(rect: [f32; 4], size: [u32; 2], rgba: Vec<u8>) -> Self {
        Self {
            rect,
            size,
            pixels: Pixels::from_rgba(size[0], size[1], rgba),
        }
    }

    /// Which part of the message it shows, in points from the message's top left corner.
    pub fn rect(&self) -> [f32; 4] {
        self.rect
    }

    /// Its size in pixels.
    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    pub fn pixels(&self) -> &Pixels {
        &self.pixels
    }

    /// The picture at the size the message had on screen. Place it at [`rect`](Self::rect) within
    /// the message's old frame.
    pub fn element(&self) -> El {
        el().size(self.rect[2], self.rect[3]).pixels(&self.pixels)
    }
}

impl fmt::Debug for Snapshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Snapshot")
            .field("rect", &self.rect)
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}
