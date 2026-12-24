//! The state of the attachment window.

use super::pages::{self, Pages};
use kisa_contracts::{
    AttachmentPreview, AttachmentPreviewService, PreviewKind, Reply, SaveOutcome, UserError,
    WindowId,
};
use kisa_kit::ui::scroll_area::ScrollBar;
use kisa_shared::attachment::attachment_preview_size;
use rune::{Image, ImageCache, Tx, task};
use std::sync::Arc;

/// Runs a change to the preview on the UI thread, from any thread. The host
/// makes it from its `AppHandle`; it drops the change when the window is gone.
pub type Post = Arc<dyn Fn(Change) + Send + Sync>;
pub type Change = Box<dyn FnOnce(&mut Preview, &mut Tx) + Send>;

pub(super) enum Content {
    Loading,
    /// It could not be fetched; the engine says why.
    Failed(UserError),
    Image(Picture),
    /// `None` while the document is being opened.
    Pdf(Option<Pages>),
    /// It is here and can be saved, but not shown.
    Unshowable(&'static str),
}

pub(super) struct Picture {
    pub image: Image,
    pub ready: bool,
}

/// What the title strip says of the file.
pub(super) struct File {
    pub name: String,
    pub size: String,
}

pub struct Preview {
    service: Arc<dyn AttachmentPreviewService>,
    window: WindowId,
    post: Post,
    pub(super) images: ImageCache,
    pub(super) file: Option<File>,
    pub(super) content: Content,
    pub(super) saving: bool,
    pub(super) save_error: Option<UserError>,
    /// The room under the title strip, in points.
    pub(super) viewport: (f32, f32),
    /// The room beside an always visible scroll bar, taken off that width.
    pub(super) gutter: f32,
    pub(super) bar: ScrollBar,
    pub(super) classic_bar: super::classic_bar::ClassicBar,
}

impl Preview {
    /// Starts loading. `window` owns the save dialog; `images` belongs to it.
    pub fn new(
        service: Arc<dyn AttachmentPreviewService>,
        window: WindowId,
        images: ImageCache,
        post: Post,
    ) -> Self {
        let answer = post.clone();
        service.load(Box::new(move |reply| {
            answer(Box::new(move |preview, tx| preview.loaded(reply, tx)));
        }));
        Self {
            service,
            window,
            post,
            images,
            file: None,
            content: Content::Loading,
            saving: false,
            save_error: None,
            viewport: (0.0, 0.0),
            gutter: 0.0,
            bar: ScrollBar::default(),
            classic_bar: super::classic_bar::ClassicBar::default(),
        }
    }

    fn loaded(&mut self, reply: Reply<AttachmentPreview>, _: &mut Tx) {
        let attachment = match reply {
            Ok(attachment) => attachment,
            Err(error) => {
                self.content = Content::Failed(error);
                return;
            }
        };
        self.file = Some(File {
            name: attachment.filename,
            size: attachment_preview_size(attachment.bytes.len() as u64),
        });
        match attachment.kind {
            PreviewKind::Image => self.show_image(&attachment.bytes),
            PreviewKind::Pdf => self.open_pdf(attachment.bytes),
        }
    }

    fn show_image(&mut self, bytes: &Arc<[u8]>) {
        let image = self.images.load(bytes.clone());
        self.content = Content::Image(Picture {
            image: image.clone(),
            ready: false,
        });
        let answer = self.post.clone();
        let started = task::spawn_background("preview-image", move || {
            let decoded = image.wait().is_ok();
            answer(Box::new(move |preview, _| preview.decoded(decoded)));
        });
        if started.is_err() {
            self.decoded(false);
        }
    }

    fn decoded(&mut self, decoded: bool) {
        match &mut self.content {
            Content::Image(picture) if decoded => picture.ready = true,
            _ => {
                self.content = Content::Unshowable("This image format could not be displayed.");
            }
        }
    }

    fn open_pdf(&mut self, bytes: Arc<[u8]>) {
        self.content = Content::Pdf(None);
        let answer = self.post.clone();
        let started = task::spawn_background("open-pdf", move || {
            let opened = pages::open(bytes);
            answer(Box::new(move |preview, tx| preview.opened(opened, tx)));
        });
        if started.is_err() {
            self.content = Content::Unshowable(PDF_UNSHOWABLE);
        }
    }

    fn opened(&mut self, pages: Option<Pages>, tx: &mut Tx) {
        self.content = match pages {
            Some(pages) => Content::Pdf(Some(pages)),
            None => Content::Unshowable(PDF_UNSHOWABLE),
        };
        self.draw_pages(tx);
    }

    pub(super) fn pages_mut(&mut self) -> Option<&mut Pages> {
        match &mut self.content {
            Content::Pdf(pages) => pages.as_mut(),
            _ => None,
        }
    }

    pub(super) fn page_near(&mut self, index: usize, near: bool, tx: &mut Tx) {
        if let Some(pages) = self.pages_mut() {
            pages.set_near(index, near);
        }
        self.draw_pages(tx);
    }

    pub(super) fn resized(&mut self, viewport: (f32, f32), gutter: f32, tx: &mut Tx) {
        self.viewport = viewport;
        self.gutter = gutter;
        self.draw_pages(tx);
    }

    /// Draws what is near and has no picture of the present width.
    pub(super) fn draw_pages(&mut self, tx: &mut Tx) {
        let pixels = (self.content_width() * tx.scale()).floor() as u32;
        let post = self.post.clone();
        if let Some(pages) = self.pages_mut() {
            pages.draw(pixels, &post);
        }
    }

    /// The height of what is shown, `width` points wide.
    fn content_height(&self, width: f32) -> f32 {
        match &self.content {
            Content::Image(picture) => picture.height(width),
            Content::Pdf(Some(pages)) => pages.total_height(width),
            _ => 0.0,
        }
    }

    /// Whether an always visible scroll bar takes its room.
    pub(super) fn overflows(&self) -> bool {
        self.content_height(self.viewport.0) > self.viewport.1
    }

    /// The width of the image and of the pages, in whole points.
    pub(super) fn content_width(&self) -> f32 {
        let gutter = if self.overflows() { self.gutter } else { 0.0 };
        (self.viewport.0 - gutter).max(0.0).floor()
    }

    pub(super) fn save(&mut self, _: &mut Tx) {
        if self.saving || self.file.is_none() {
            return;
        }
        self.saving = true;
        self.save_error = None;
        let answer = self.post.clone();
        self.service.save(
            self.window,
            Box::new(move |reply: Reply<SaveOutcome>| {
                answer(Box::new(move |preview, _| {
                    preview.saving = false;
                    preview.save_error = reply.err();
                }));
            }),
        );
    }
}

pub(super) const PDF_UNSHOWABLE: &str = "This PDF could not be displayed.";

impl Picture {
    pub fn height(&self, width: f32) -> f32 {
        match self.image.intrinsic_size() {
            Some([w, h]) if self.ready && w > 0.0 => width * h / w,
            _ => 0.0,
        }
    }
}
