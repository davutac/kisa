//! A line about one thing, such as an attachment: a picture, a title over a
//! description, and buttons.

use crate::font;
use crate::icons;
use crate::look::Look;
use crate::paint::radius;
use crate::theme::pct;
use crate::ui::surface::field_fill;
use rune::{El, Icon, col, row, text};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum ItemVariant {
    #[default]
    Default,
    Outline,
    Muted,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum ItemSize {
    #[default]
    Default,
    Xs,
}

pub struct Item {
    title: String,
    description: Option<String>,
    media: Option<Media>,
    actions: Vec<El>,
    variant: ItemVariant,
    size: ItemSize,
}

enum Media {
    Icon(&'static Icon),
    Image(El),
}

impl Item {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            description: None,
            media: None,
            actions: Vec::new(),
            variant: ItemVariant::default(),
            size: ItemSize::default(),
        }
    }

    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn icon(mut self, art: &'static Icon) -> Self {
        self.media = Some(Media::Icon(art));
        self
    }

    /// A picture that fills the box it gets.
    pub fn image(mut self, picture: El) -> Self {
        self.media = Some(Media::Image(picture));
        self
    }

    pub fn action(mut self, button: El) -> Self {
        self.actions.push(button);
        self
    }

    pub fn variant(mut self, variant: ItemVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn size(mut self, size: ItemSize) -> Self {
        self.size = size;
        self
    }

    pub fn build(self, look: Look) -> El {
        let theme = look.theme;
        let small = self.size == ItemSize::Xs;
        // The border is one point, and has no colour in any variant.
        let mut item = row()
            .w_full()
            .items_center()
            .gap(10.0)
            .px(if small { 11.0 } else { 13.0 })
            .py(if small { 9.0 } else { 11.0 })
            .radius(radius::MD)
            .focus_ring(2.0, 0.0, theme.ring)
            .role("listitem");
        item = match self.variant {
            ItemVariant::Default => item,
            ItemVariant::Outline => item.fill(field_fill(look)),
            ItemVariant::Muted => item.fill(pct(theme.muted, 0.5)),
        };
        if let Some(media) = self.media {
            let media = match media {
                Media::Icon(art) => row().center().child(
                    icons::stroke(art, 16.0, 2.0)
                        .color(theme.foreground)
                        .a11y_hidden(),
                ),
                Media::Image(picture) => {
                    let side = if small { 24.0 } else { 32.0 };
                    row()
                        .w(side)
                        .h(side)
                        .clip_rounded(radius::SM)
                        .child(picture.w_full().h_full())
                }
            };
            // Beside two lines it stands by the first.
            item = item.child(if self.description.is_some() {
                media.self_start().mt(2.0)
            } else {
                media
            });
        }
        let mut content = col()
            .items_stretch()
            .grow(1.0)
            .shrink()
            .flex_basis(0.0)
            .min_w(0.0)
            .gap(if small { 2.0 } else { 4.0 })
            .child(
                text(self.title)
                    .font(font::medium(font::sized(12.0, font::leading::SNUG)))
                    .color(theme.foreground)
                    .truncate(),
            );
        if let Some(description) = self.description {
            content = content.child(
                text(description)
                    .font(font::XS_RELAXED)
                    .color(theme.muted_foreground)
                    .wrap()
                    .max_lines(2),
            );
        }
        item = item.child(content);
        if self.actions.is_empty() {
            item
        } else {
            item.child(row().items_center().gap(8.0).children(self.actions))
        }
    }
}
