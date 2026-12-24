//! What stands where a list has nothing in it.

use crate::font;
use crate::icons;
use crate::look::Look;
use crate::paint::radius;
use rune::{Align, El, Icon, col, text};

pub struct Empty {
    title: String,
    description: Option<String>,
    media: Option<El>,
    icon: Option<(&'static Icon, f32)>,
    content: Vec<El>,
}

impl Empty {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            description: None,
            media: None,
            icon: None,
            content: Vec::new(),
        }
    }

    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// An icon on its tile.
    pub fn icon(self, art: &'static Icon) -> Self {
        self.icon_stroke(art, 2.0)
    }

    pub fn icon_stroke(mut self, art: &'static Icon, stroke: f32) -> Self {
        self.icon = Some((art, stroke));
        self
    }

    /// A picture of the caller's own, without a tile.
    pub fn media(mut self, media: El) -> Self {
        self.media = Some(media);
        self
    }

    /// Buttons and the like under the text.
    pub fn child(mut self, child: El) -> Self {
        self.content.push(child);
        self
    }

    pub fn build(self, look: Look) -> El {
        let theme = look.theme;
        let mut header = col().max_w(384.0).items_center().gap(4.0);
        if let Some((art, stroke)) = self.icon {
            header = header.child(
                col()
                    .size(32.0, 32.0)
                    .mb(8.0)
                    .radius(radius::MD)
                    .center()
                    .fill(theme.muted)
                    .child(icons::stroke(art, 16.0, stroke).color(theme.foreground)),
            );
        }
        if let Some(media) = self.media {
            header = header.child(media.mb(8.0));
        }
        header = header.child(
            text(self.title)
                .font(font::tight(font::medium(font::SM)))
                .color(theme.foreground)
                .align(Align::Center)
                .wrap(),
        );
        if let Some(description) = self.description {
            header = header.child(
                text(description)
                    .font(font::XS_RELAXED)
                    .color(theme.muted_foreground)
                    .align(Align::Center)
                    .wrap(),
            );
        }
        let mut empty = col()
            .w_full()
            .min_w(0.0)
            .grow(1.0)
            .center()
            .gap(16.0)
            .padding(24.0)
            .child(header);
        if !self.content.is_empty() {
            empty = empty.child(
                col()
                    .w_full()
                    .max_w(384.0)
                    .items_center()
                    .gap(8.0)
                    .children(self.content),
            );
        }
        empty
    }
}
