//! A field with something beside its text inside the same box: an icon, a key
//! hint, a clear button.

use crate::font;
use crate::icons;
use crate::island::still;
use crate::look::Look;
use crate::paint::radius;
use crate::ui::button::{Button, Size, Variant};
use crate::ui::input::{Input, field_box_for};
use crate::ui::surface::dimmed;
use rune::{El, Icon, row};

/// What the addon holds decides how close it stands to the edge.
enum Addon {
    /// Icons and text, 8 from the edge.
    Plain(El),
    /// Buttons and key caps, 4.4 closer.
    Tight(El),
}

impl Addon {
    fn margin(&self) -> f32 {
        match self {
            Self::Plain(_) => 0.0,
            Self::Tight(_) => -4.4,
        }
    }

    fn into_el(self) -> El {
        match self {
            Self::Plain(el) | Self::Tight(el) => el,
        }
    }
}

pub struct InputGroup<'a> {
    input: Input<'a>,
    start: Option<Addon>,
    end: Option<Addon>,
    height: f32,
    invalid: bool,
    disabled: bool,
}

impl<'a> InputGroup<'a> {
    /// Set `disabled` and `invalid` here, not on the input.
    pub fn new(input: Input<'a>) -> Self {
        Self {
            input,
            start: None,
            end: None,
            height: 28.0,
            invalid: false,
            disabled: false,
        }
    }

    pub fn start_icon(mut self, look: Look, art: &'static Icon) -> Self {
        self.start = Some(Addon::Plain(addon_icon(look, art)));
        self
    }

    pub fn start(mut self, el: El) -> Self {
        self.start = Some(Addon::Plain(el));
        self
    }

    pub fn end(mut self, el: El) -> Self {
        self.end = Some(Addon::Plain(el));
        self
    }

    /// A button from [`group_button`], or key caps from
    /// [`kbd_in_field`](crate::ui::kbd::kbd_in_field).
    pub fn end_tight(mut self, el: El) -> Self {
        self.end = Some(Addon::Tight(el));
        self
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    pub fn invalid(mut self, invalid: bool) -> Self {
        self.invalid = invalid;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn build(self, look: Look) -> El {
        // 1 for the transparent border; the text keeps 6 beside an addon and
        // 8 at a bare edge.
        let gap = |addon: &Option<Addon>| if addon.is_some() { 6.0 } else { 8.0 };
        let key = self.input.key().to_owned();
        let editor = row()
            .h_full()
            .grow(1.0)
            .min_w(0.0)
            .items_center()
            .pl(gap(&self.start))
            .pr(gap(&self.end))
            .child(
                self.input
                    .invalid(self.invalid)
                    .disabled(self.disabled)
                    .bare(look),
            );
        let mut group = field_box_for(look, &key, self.invalid)
            .w_full()
            .min_w(0.0)
            .h(self.height)
            .px(1.0)
            .items_center();
        if let Some(start) = self.start {
            let margin = start.margin();
            group = group.child(
                row()
                    .items_center()
                    .gap(4.0)
                    .pl(8.0 + margin)
                    .child(still(start.into_el())),
            );
        }
        group = group.child(editor);
        if let Some(end) = self.end {
            let margin = end.margin();
            group = group.child(
                row()
                    .items_center()
                    .gap(4.0)
                    .pr(8.0 + margin)
                    .child(still(end.into_el())),
            );
        }
        dimmed(look, group, self.disabled)
    }
}

fn addon_icon(look: Look, art: &'static Icon) -> El {
    icons::stroke(art, 14.0, 2.0).color(look.theme.muted_foreground)
}

/// `InputGroupButton`: a ghost button sized for the inside of a field. Give
/// the button its icon first.
pub fn group_button(button: Button) -> Button {
    button
        .variant(Variant::Ghost)
        .size(Size::Xs)
        .corners([radius::SM - 2.0; 4])
        .px(4.0)
        .font(font::medium(font::XS_RELAXED))
        .icon_size(12.0)
}
