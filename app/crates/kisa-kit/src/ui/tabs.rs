//! Tabs, in a row or, as in the settings, in a column.

use crate::font;
use crate::icons;
use crate::island::still;
use crate::look::Look;
use crate::paint::radius;
use crate::theme::pct;
use rune::{El, Icon, Orientation, Tx, col, row, text};
use rune_headless::TabItem;

/// 16 above, a line of 16, 4 below.
const HEADING: f32 = 36.0;

pub struct Tab {
    id: String,
    label: String,
    icon: Option<&'static Icon>,
    heading: Option<String>,
    disabled: bool,
}

impl Tab {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            heading: None,
            disabled: false,
        }
    }

    /// A title over this tab and those that follow, in a column of tabs. It
    /// is for the eye: a tab list may hold nothing but tabs.
    pub fn heading(mut self, heading: impl Into<String>) -> Self {
        self.heading = Some(heading.into());
        self
    }

    pub fn icon(mut self, art: &'static Icon) -> Self {
        self.icon = Some(art);
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// The strip of tabs and, below or beside it, the chosen tab's panel.
pub struct Tabs {
    key: String,
    name: String,
    vertical: bool,
    tabs: Vec<Tab>,
    current: String,
}

impl Tabs {
    pub fn new(
        key: impl Into<String>,
        name: impl Into<String>,
        current: impl Into<String>,
    ) -> Self {
        Self {
            key: key.into(),
            name: name.into(),
            vertical: false,
            tabs: Vec::new(),
            current: current.into(),
        }
    }

    pub fn vertical(mut self) -> Self {
        self.vertical = true;
        self
    }

    pub fn tab(mut self, tab: Tab) -> Self {
        self.tabs.push(tab);
        self
    }

    /// Returns the strip and the panel apart, for the caller to lay out.
    /// Arrow keys choose as they move.
    pub fn build<S: 'static>(
        self,
        look: Look,
        panel: El,
        on_select: impl Fn(&mut S, &str, &mut Tx) + 'static,
    ) -> (El, El) {
        let vertical = self.vertical;
        let chosen = self
            .tabs
            .iter()
            .position(|tab| tab.id == self.current)
            .unwrap_or(0);
        let mut headless = rune_headless::Tabs::new(self.key)
            .label(self.name)
            .orientation(if vertical {
                Orientation::Vertical
            } else {
                Orientation::Horizontal
            })
            .selected(chosen)
            .tablist(
                if vertical {
                    col().items_stretch()
                } else {
                    row()
                }
                .gap(2.0),
            )
            .on_select_tx(move |s: &mut S, _, id: &str, tx: &mut Tx| on_select(s, id, tx));
        let mut panel = Some(panel);
        for (at, tab) in self.tabs.into_iter().enumerate() {
            let selected = at == chosen;
            let mut item = TabItem::new(tab.id.clone(), tab.label.clone())
                .disabled(tab.disabled)
                .trigger(face(look, &tab, selected, vertical));
            if selected && let Some(panel) = panel.take() {
                item = item.panel(panel);
            }
            headless = headless.tab(item);
        }
        let (strip, panel) = headless.build_parts();
        (strip, panel.unwrap_or_else(col))
    }
}

/// Nothing in a tab eases: its colours change at once, as the source has no
/// transition here.
fn face(look: Look, tab: &Tab, selected: bool, vertical: bool) -> El {
    let theme = look.theme;
    let style = font::sized(13.0, font::leading::SM);
    let ink = |el: El| {
        if selected {
            el.color(theme.foreground)
        } else {
            el.color(theme.muted_foreground)
                .group_color(theme.foreground)
        }
    };
    let mut face = row()
        .h(32.0)
        .min_w(0.0)
        .px(8.0)
        .gap(10.0)
        .items_center()
        .radius(radius::MD)
        .focus_ring(2.0, -2.0, theme.ring);
    face = if tab.disabled {
        face.opacity(0.5)
    } else {
        face.hover_group_pointer()
    };
    if selected {
        // The dark theme's fill outranks the column's, and its hover both.
        let light = if vertical {
            theme.sidebar_accent
        } else {
            theme.muted
        };
        face = face.fill(theme.pick(light, theme.muted));
        if theme.dark && !tab.disabled {
            face = face.hover_fill(pct(theme.muted, 0.5));
        }
    } else if !tab.disabled {
        face = face.hover_fill(pct(theme.muted, theme.pick(1.0, 0.5)));
    }
    if let Some(art) = tab.icon {
        face = face.child(ink(icons::stroke(art, 16.0, 2.0)).a11y_hidden());
    }
    if let Some(heading) = &tab.heading {
        // Outside the tab's own box, so that neither its fill nor its ring
        // reaches over the title.
        face = face.mt(HEADING).child(
            text(heading.clone())
                .font(font::medium(font::XS))
                .color(theme.muted_foreground)
                .absolute(8.0, 16.0 - HEADING)
                .inert()
                .a11y_hidden(),
        );
    }
    still(
        face.child(
            ink(text(tab.label.clone()).font(if selected { font::medium(style) } else { style }))
                .truncate()
                .shrink()
                .min_w(0.0)
                .a11y_hidden(),
        ),
    )
}
