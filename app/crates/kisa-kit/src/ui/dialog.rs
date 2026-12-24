//! Dialogs over a dimmed and blurred window.

use crate::font;
use crate::icons::lucide::X;
use crate::look::Look;
use crate::paint::{hairline, radius};
use crate::popup::{dialog_backdrop, dialog_layer, dialog_panel};
use crate::ui::button::{Button, Size};
use rune::{El, IntoTextStr, Tx, col, el, row, text};
use rune_headless::Dialog as Headless;
use std::rc::Rc;

/// `max-w-sm`.
const WIDTH: f32 = 384.0;
/// What stays free beside a dialog in a narrow window.
const MARGIN: f32 = 32.0;

pub struct Dialog {
    key: String,
    title: String,
    shows_title: bool,
    description: Option<El>,
    description_text: Option<String>,
    alert: bool,
    closable: bool,
    close_button: bool,
    outside: bool,
    width: f32,
    height: Option<f32>,
    padding: f32,
    gap: f32,
    focus_return: Option<String>,
    children: Vec<El>,
    footer: Vec<El>,
}

impl Dialog {
    /// The title names the dialog. It shows at the top unless
    /// [`hide_title`](Self::hide_title) says otherwise.
    pub fn new(key: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            title: title.into(),
            shows_title: true,
            description: None,
            description_text: None,
            alert: false,
            closable: true,
            close_button: true,
            outside: true,
            width: WIDTH,
            height: None,
            padding: 16.0,
            gap: 16.0,
            focus_return: None,
            children: Vec::new(),
            footer: Vec::new(),
        }
    }

    /// An alert dialog: it wants an answer, so it has no close button and a
    /// press beside it does nothing. Escape still answers no.
    pub fn alert(key: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            alert: true,
            close_button: false,
            outside: false,
            gap: 12.0,
            ..Self::new(key, title)
        }
    }

    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description_text = Some(description.into());
        self
    }

    /// A description of the caller's own making, and how it reads out.
    pub fn description_el(mut self, description: El, spoken: impl Into<String>) -> Self {
        self.description = Some(description);
        self.description_text = Some(spoken.into());
        self
    }

    /// Leaves the title to assistive technology, for dialogs that draw their
    /// own head.
    pub fn hide_title(mut self) -> Self {
        self.shows_title = false;
        self
    }

    /// `false` keeps the dialog open whatever the user does, while something
    /// runs that must finish.
    pub fn closable(mut self, closable: bool) -> Self {
        self.closable = closable;
        self
    }

    pub fn without_close_button(mut self) -> Self {
        self.close_button = false;
        self
    }

    pub fn width(mut self, points: f32) -> Self {
        self.width = points;
        self
    }

    /// A height of its own; otherwise it is as high as what is in it, up to
    /// the window's.
    pub fn height(mut self, points: f32) -> Self {
        self.height = Some(points);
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

    /// The key of what gets the focus once the dialog has closed. Without it
    /// the focus goes back to where it was.
    pub fn focus_return(mut self, key: impl Into<String>) -> Self {
        self.focus_return = Some(key.into());
        self
    }

    pub fn child(mut self, child: El) -> Self {
        self.children.push(child);
        self
    }

    /// The buttons at the bottom, at the trailing edge.
    pub fn footer(mut self, buttons: impl IntoIterator<Item = El>) -> Self {
        self.footer.extend(buttons);
        self
    }

    fn head(&mut self, look: Look) -> Option<El> {
        let described = match (self.description.take(), &self.description_text) {
            (Some(description), _) => Some(description),
            (None, Some(description)) if self.shows_title => {
                Some(dialog_description(look, description.clone()))
            }
            _ => None,
        };
        if !self.shows_title {
            return described;
        }
        Some(
            col()
                .items_stretch()
                .gap(4.0)
                .child(dialog_title(look, self.title.clone()))
                .children(described),
        )
    }

    /// Puts the dialog into `layer` while it is open. `on_close` runs when the
    /// user dismisses it: Escape, the close button, a press beside it.
    pub fn build<S: 'static>(
        mut self,
        look: Look,
        open: bool,
        on_close: impl Fn(&mut S, &mut Tx) + 'static,
        layer: &mut Vec<El>,
    ) {
        if !open {
            return;
        }
        let theme = look.theme;
        let on_close = Rc::new(on_close);
        let (wide, high) = look.window;
        let mut panel = hairline(
            col()
                .items_stretch()
                .w(self.width.min(wide - MARGIN))
                .max_h(high)
                .padding(self.padding)
                .gap(self.gap)
                .radius(radius::XL)
                .fill(theme.popover),
            theme.foreground,
        )
        // A press between the controls must not take the focus from them.
        .child(Headless::focus_shield());
        if let Some(height) = self.height {
            panel = panel.h(height.min(high));
        }
        panel = panel
            .children(self.head(look))
            .children(std::mem::take(&mut self.children));
        if !self.footer.is_empty() {
            panel = panel.child(dialog_footer(std::mem::take(&mut self.footer)));
        }
        if self.close_button {
            let close = Rc::clone(&on_close);
            panel = panel.child(
                el().pin(None, Some(8.0), Some(8.0), None).child(
                    Button::icon_only(format!("{}-close", self.key), "Close", &X)
                        .size(Size::IconSm)
                        .disabled(!self.closable)
                        .on_press(move |s: &mut S, tx: &mut Tx| close(s, tx))
                        .build(look),
                ),
            );
        }
        let mut dialog = if self.alert {
            Headless::alert(&self.key)
        } else {
            Headless::new(&self.key).click_outside(self.outside)
        }
        .open(true)
        .label(self.title)
        .close_disabled(!self.closable)
        .scrim(dialog_backdrop(look))
        .layer_box(dialog_layer(look))
        .content(dialog_panel(panel))
        .on_close_tx(move |s: &mut S, tx: &mut Tx| on_close(s, tx));
        if let Some(description) = self.description_text {
            dialog = dialog.description(description);
        }
        if let Some(key) = self.focus_return {
            dialog = dialog.focus_return(key);
        }
        dialog.build(layer);
    }
}

pub fn dialog_title(look: Look, title: impl IntoTextStr) -> El {
    text(title)
        .font(font::medium(font::SM))
        .color(look.theme.popover_foreground)
        .wrap()
}

pub fn dialog_description(look: Look, description: impl IntoTextStr) -> El {
    text(description)
        .font(font::XS_RELAXED)
        .color(look.theme.muted_foreground)
        .wrap()
}

/// Buttons in a row at the trailing edge, none narrower than 64. The arrow keys
/// move between them, as Tab does.
pub fn dialog_footer(buttons: impl IntoIterator<Item = El>) -> El {
    row()
        .justify_end()
        .gap(8.0)
        .directional_focus()
        .children(buttons.into_iter().map(|button| button.min_w(64.0)))
}
