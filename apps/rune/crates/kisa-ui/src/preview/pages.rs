//! The pages of a PDF, drawn off the UI thread and only near the viewport.
//!
//! A drawn page is large (some 12 MB at 920 points on a Retina display), so a
//! page that scrolls far away gives its picture back and keeps only its shape.

use super::state::{Content, Post};
use rune::{ImageCache, PdfPreview, Pixels, Tx, task};
use std::sync::Arc;

/// How far outside the viewport a page is already drawn, in points.
pub(super) const NEAR: f32 = 900.0;
/// What a page is taken to be tall until it has been drawn once.
const UNKNOWN_HEIGHT: f32 = 792.0;
/// Between pages, in points.
pub(super) const GAP: f32 = 24.0;
/// Enough to learn a page's shape, which only a drawn page tells.
const PROBE: u32 = 512;

#[derive(Default)]
pub(super) struct Page {
    near: bool,
    /// Height over width, known once it was drawn.
    shape: Option<f32>,
    pub picture: Option<Pixels>,
    /// The width in pixels it was drawn for.
    drawn_at: u32,
    /// Being drawn. One at a time for each page, however often the size changes.
    busy: bool,
    pub failed: bool,
}

pub(super) struct Pages {
    document: Arc<PdfPreview>,
    pub pages: Vec<Page>,
}

/// A page's pixels for a width.
struct Drawn {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl Pages {
    pub fn new(document: PdfPreview) -> Self {
        let count = document.page_count();
        Self {
            document: Arc::new(document),
            pages: std::iter::repeat_with(Page::default).take(count).collect(),
        }
    }

    /// The height of a page `width` points wide.
    pub fn height(&self, index: usize, width: f32) -> f32 {
        self.pages[index]
            .shape
            .map_or(UNKNOWN_HEIGHT, |shape| (width * shape).floor())
    }

    pub fn total_height(&self, width: f32) -> f32 {
        let pages: f32 = (0..self.pages.len())
            .map(|index| self.height(index, width))
            .sum();
        pages + GAP * self.pages.len().saturating_sub(1) as f32
    }

    pub fn set_near(&mut self, index: usize, near: bool) {
        let Some(page) = self.pages.get_mut(index) else {
            return;
        };
        page.near = near;
        if !near {
            page.picture = None;
            page.drawn_at = 0;
        }
    }

    /// Draws every page near the viewport that has no picture `pixels` wide. It
    /// keeps an older picture, scaled, until the new one is there.
    pub fn draw(&mut self, pixels: u32, post: &Post) {
        if pixels == 0 {
            return;
        }
        for (index, page) in self.pages.iter_mut().enumerate() {
            if !page.near || page.busy || page.failed || page.drawn_at == pixels {
                continue;
            }
            page.busy = true;
            let (document, answer) = (self.document.clone(), post.clone());
            let started = task::spawn_background("pdf-page", move || {
                let drawn = rasterize(&document, index, pixels);
                answer(Box::new(move |preview, tx| {
                    preview.page_drawn(index, pixels, drawn, tx);
                }));
            });
            if started.is_err() {
                page.busy = false;
                page.failed = true;
            }
        }
    }

    fn drawn(&mut self, index: usize, pixels: u32, drawn: Option<Drawn>, images: &ImageCache) {
        let Some(page) = self.pages.get_mut(index) else {
            return;
        };
        page.busy = false;
        let Some(drawn) = drawn else {
            page.failed = true;
            return;
        };
        page.shape = Some(drawn.height as f32 / drawn.width as f32);
        // It scrolled away meanwhile.
        if page.near {
            let image = images.rgba(drawn.width, drawn.height, drawn.rgba);
            page.picture = Some(image.pixels().clone());
            page.drawn_at = pixels;
        }
    }
}

impl super::Preview {
    fn page_drawn(&mut self, index: usize, pixels: u32, drawn: Option<Drawn>, tx: &mut Tx) {
        if let Content::Pdf(Some(pages)) = &mut self.content {
            pages.drawn(index, pixels, drawn, &self.images);
        }
        // The width may have changed while it was drawn.
        self.draw_pages(tx);
    }
}

/// Blocking. The renderer is told the longer edge, not the width, so a small
/// drawing finds the shape first and a page a pixel off is drawn once more. Past
/// the renderer's largest edge the page is drawn smaller and scaled up.
fn rasterize(document: &PdfPreview, index: usize, width: u32) -> Option<Drawn> {
    let probe = document.rasterize(index, PROBE).ok()?;
    if probe.width == 0 || probe.height == 0 {
        return None;
    }
    let edge_for = |edge: u32, drawn: u32| {
        let edge = f64::from(edge) * f64::from(width) / f64::from(drawn);
        (edge.round() as u32).clamp(1, PdfPreview::MAX_EDGE_PX)
    };
    let edge = edge_for(PROBE, probe.width);
    let mut page = document.rasterize(index, edge).ok()?;
    let closer = edge_for(edge, page.width.max(1));
    if page.width != width && closer != edge {
        page = document.rasterize(index, closer).ok()?;
    }
    Some(Drawn {
        width: page.width,
        height: page.height,
        rgba: page.rgba,
    })
}

/// Blocking. Fails for a file that is no PDF, is damaged or asks for a password.
pub(super) fn open(bytes: Arc<[u8]>) -> Option<Pages> {
    PdfPreview::open(bytes).ok().map(Pages::new)
}
