//! A small panel that opens from a button and holds controls or details.

use crate::font;
use crate::look::Look;
use crate::paint::{hairline, radius, shadow, shadows};
use crate::popup::popup_shell;
use crate::ui::Lens;
use crate::ui::button::Button;
use rune::{Align, El, HasPopup, IntoTextStr, Side, Tx, col, text};
use rune_headless::{Dismiss, content_key, scrim_key, trigger_key};
use std::rc::Rc;

pub struct Popover {
    key: String,
    name: String,
    side: Side,
    align: Align,
    width: Option<f32>,
    padding: f32,
    gap: f32,
    children: Vec<El>,
}

impl Popover {
    /// `name` is what the panel is called: its title.
    pub fn new(key: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            name: name.into(),
            side: Side::Bottom,
            align: Align::Center,
            width: Some(288.0),
            padding: 10.0,
            gap: 16.0,
            children: Vec::new(),
        }
    }

    pub fn side(mut self, side: Side) -> Self {
        self.side = side;
        self
    }

    pub fn align(mut self, align: Align) -> Self {
        self.align = align;
        self
    }

    /// `None` is `w-fit`.
    pub fn width(mut self, points: Option<f32>) -> Self {
        self.width = points;
        self
    }

    pub fn padding(mut self, points: f32) -> Self {
        self.padding = points;
        self
    }

    pub fn gap(mut self, points: f32) -> Self {
        self.gap = points;
        self
    }

    pub fn child(mut self, child: El) -> Self {
        self.children.push(child);
        self
    }

    /// Returns the trigger, keyed `{key}-trigger`, and puts the open panel
    /// into `layer`. The control marked `autofocus`, or else the first, takes
    /// the focus.
    pub fn build<S: 'static>(
        self,
        look: Look,
        trigger: Button,
        open: bool,
        lens: impl Fn(&mut S) -> &mut bool + 'static,
        layer: &mut Vec<El>,
    ) -> El {
        let lens: Lens<S, bool> = Rc::new(lens);
        let anchor = trigger_key(&self.key);
        let toggle = Rc::clone(&lens);
        let trigger = trigger
            .popup(HasPopup::Dialog, open)
            .keyed(anchor.clone())
            .on_press(move |s: &mut S, _: &mut Tx| {
                let open = toggle(s);
                *open = !*open;
            })
            .build(look);
        if open {
            let mut panel = popover_panel(look)
                .padding(self.padding)
                .gap(self.gap)
                .children(self.children);
            if let Some(width) = self.width {
                panel = panel.w(width);
            }
            let surface = popup_shell(look, self.side, self.align, panel)
                .key(content_key(&self.key))
                .role("dialog")
                .label(self.name)
                .focus_return(&anchor);
            let surface = Dismiss::modal_tx(scrim_key(&self.key), move |s: &mut S, _: &mut Tx| {
                *lens(s) = false;
            })
            .mount_anchored(surface, &anchor, layer)
            .anchored(anchor, self.side, self.align, 4.0);
            layer.push(surface);
        }
        trigger
    }
}

/// The box of a popover, without padding or size.
pub fn popover_panel(look: Look) -> El {
    let theme = look.theme;
    shadows(
        hairline(
            col().items_stretch().radius(radius::LG).fill(theme.popover),
            theme.foreground,
        ),
        shadow::MD,
    )
}

pub fn popover_title(look: Look, title: impl IntoTextStr) -> El {
    text(title)
        .font(font::medium(font::SM))
        .color(look.theme.popover_foreground)
        .wrap()
}

pub fn popover_description(look: Look, description: impl IntoTextStr) -> El {
    text(description)
        .font(font::XS)
        .color(look.theme.muted_foreground)
        .wrap()
}
