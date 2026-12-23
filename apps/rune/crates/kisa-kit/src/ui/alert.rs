//! The box that says something went wrong, in place.

use crate::font;
use crate::icons;
use crate::look::Look;
use crate::paint::radius;
use crate::theme::pct;
use rune::{El, Icon, col, row, text};

pub struct Alert {
    title: String,
    description: Option<String>,
    icon: Option<El>,
    action: Option<El>,
    destructive: bool,
}

impl Alert {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            description: None,
            icon: None,
            action: None,
            destructive: false,
        }
    }

    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn icon(mut self, art: &'static Icon) -> Self {
        self.icon = Some(icons::stroke(art, 14.0, 2.0));
        self
    }

    /// Top right, over the text's own margin.
    pub fn action(mut self, action: El) -> Self {
        self.action = Some(action);
        self
    }

    pub const fn destructive(mut self) -> Self {
        self.destructive = true;
        self
    }

    pub fn build(self, look: Look) -> El {
        let theme = look.theme;
        let (ink, soft) = if self.destructive {
            (theme.destructive, pct(theme.destructive, 0.9))
        } else {
            (theme.card_foreground, theme.muted_foreground)
        };
        let mut lines = col().gap(2.0).grow(1.0).min_w(0.0).child(
            text(self.title)
                .font(font::medium(font::XS_RELAXED))
                .color(ink)
                .wrap(),
        );
        if let Some(description) = self.description {
            lines = lines.child(text(description).font(font::XS_RELAXED).color(soft).wrap());
        }
        let mut alert = row()
            .role("alert")
            .w_full()
            .items_start()
            .gap(6.0)
            .py(6.0)
            .pl(8.0)
            .pr(if self.action.is_some() { 72.0 } else { 8.0 })
            .radius(radius::LG)
            .border(1.0, theme.border)
            .border_layout()
            .fill(theme.card);
        if let Some(icon) = self.icon {
            alert = alert.child(icon.color(ink).mt(2.0));
        }
        alert = alert.child(lines);
        if let Some(action) = self.action {
            alert = alert.child(action.pin(None, Some(6.0), Some(8.0), None));
        }
        alert
    }
}
