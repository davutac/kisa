//! Shared button styles, sizes and interaction states.

use crate::font;
use crate::icons;
use crate::island::still;
use crate::look::Look;
use crate::motion::{press_scale, secs};
use crate::paint::radius;
use crate::theme::pct;
use crate::ui::ai::{AiLight, AiShape, ai_light};
use crate::ui::surface::{dimmed, field_fill, invalid_ring, tint};
use rune::{
    Anim, Color, El, HasPopup, Icon, IntoPressHandler, KeyHandler, TextStyle, TxHandler, col, el,
    row, text,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Variant {
    #[default]
    Default,
    Outline,
    Secondary,
    Ghost,
    Destructive,
    Ai,
    Link,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Size {
    Xs,
    Sm,
    #[default]
    Default,
    Lg,
    /// Squares for a lone icon.
    IconXs,
    IconSm,
    Icon,
    IconLg,
}

impl Size {
    pub const fn height(self) -> f32 {
        match self {
            Self::Xs | Self::IconXs => 20.0,
            Self::Sm | Self::IconSm => 24.0,
            Self::Default | Self::Icon => 28.0,
            Self::Lg | Self::IconLg => 32.0,
        }
    }

    pub const fn icon(self) -> f32 {
        match self {
            Self::Xs | Self::IconXs => 10.0,
            Self::Sm | Self::IconSm => 12.0,
            Self::Default | Self::Icon => 14.0,
            Self::Lg | Self::IconLg => 16.0,
        }
    }

    pub const fn radius(self) -> f32 {
        match self {
            Self::Xs | Self::IconXs => radius::SM,
            _ => radius::MD,
        }
    }

    const fn square(self) -> bool {
        matches!(
            self,
            Self::IconXs | Self::IconSm | Self::Icon | Self::IconLg
        )
    }

    const fn font(self) -> TextStyle {
        font::medium(match self {
            Self::Xs => font::sized(10.0, font::leading::RELAXED),
            _ => font::XS_RELAXED,
        })
    }

    /// Room at a side, the 1-point transparent border included.
    const fn padding(self, beside_icon: bool) -> f32 {
        let edge = match self {
            Self::Lg => 10.0,
            _ => 8.0,
        };
        if beside_icon { edge - 1.0 } else { edge + 1.0 }
    }
}

/// The colours of a variant at rest, under the pointer and with its popup open.
#[derive(Clone, Copy)]
struct Paint {
    fill: Color,
    hover: Color,
    ink: Color,
    hover_ink: Color,
    open: Option<(Color, Color)>,
}

fn paint(look: Look, variant: Variant, inherited: Color) -> Paint {
    let theme = look.theme;
    let clear = Color::TRANSPARENT;
    let opened = Some((theme.muted, theme.foreground));
    match variant {
        Variant::Default => Paint {
            fill: theme.primary,
            hover: pct(theme.primary, 0.8),
            ink: theme.primary_foreground,
            hover_ink: theme.primary_foreground,
            open: None,
        },
        Variant::Outline => Paint {
            fill: field_fill(look),
            hover: pct(theme.input, 0.5),
            ink: inherited,
            hover_ink: theme.foreground,
            open: opened,
        },
        Variant::Secondary => Paint {
            fill: theme.secondary,
            hover: pct(theme.secondary, 0.8),
            ink: theme.secondary_foreground,
            hover_ink: theme.secondary_foreground,
            open: Some((theme.secondary, theme.secondary_foreground)),
        },
        Variant::Ghost => Paint {
            fill: clear,
            hover: pct(theme.muted, theme.pick(1.0, 0.5)),
            ink: inherited,
            hover_ink: theme.foreground,
            open: opened,
        },
        Variant::Destructive => Paint {
            fill: pct(theme.destructive, theme.pick(0.1, 0.2)),
            hover: pct(theme.destructive, theme.pick(0.2, 0.3)),
            ink: theme.destructive,
            hover_ink: theme.destructive,
            open: None,
        },
        Variant::Ai => Paint {
            fill: clear,
            hover: clear,
            ink: theme.foreground,
            hover_ink: theme.foreground,
            open: None,
        },
        Variant::Link => Paint {
            fill: clear,
            hover: clear,
            ink: theme.primary,
            hover_ink: theme.primary,
            open: None,
        },
    }
}

/// The look a pressed toggle takes on over its variant's.
#[derive(Clone, Copy)]
pub(crate) struct Pressed {
    pub on: bool,
    pub fill: Color,
    pub hover: Color,
    pub ink: Color,
}

/// A button. Give it a [`label`](Self::label) that shows or a
/// [`name`](Self::name) that is only read out.
pub struct Button {
    key: String,
    label: Option<String>,
    name: Option<String>,
    description: Option<String>,
    variant: Variant,
    size: Size,
    start: Option<El>,
    end: Option<El>,
    content: Vec<El>,
    icon: Option<(&'static Icon, f32, Option<f32>)>,
    end_icon: Option<(&'static Icon, f32)>,
    ink: Option<Color>,
    disabled: bool,
    focusable_when_disabled: bool,
    working: bool,
    invalid: bool,
    popup: Option<(HasPopup, bool)>,
    expanded: Option<bool>,
    presses: bool,
    grow: bool,
    height: Option<f32>,
    corners: Option<[f32; 4]>,
    joined: bool,
    px: Option<f32>,
    gap: f32,
    truncate: bool,
    font: Option<TextStyle>,
    key_down: Option<KeyHandler>,
    pub(crate) pressed: Option<Pressed>,
    press: Option<TxHandler>,
}

impl Button {
    pub fn new(key: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            label: None,
            name: None,
            description: None,
            variant: Variant::default(),
            size: Size::default(),
            start: None,
            end: None,
            content: Vec::new(),
            icon: None,
            end_icon: None,
            ink: None,
            disabled: false,
            focusable_when_disabled: false,
            working: false,
            invalid: false,
            popup: None,
            expanded: None,
            presses: true,
            grow: false,
            height: None,
            corners: None,
            joined: false,
            px: None,
            gap: 4.0,
            truncate: false,
            font: None,
            key_down: None,
            pressed: None,
            press: None,
        }
    }

    /// The icon buttons of toolbars and rows: ghost, square, with a name.
    pub fn icon_only(key: impl Into<String>, name: impl Into<String>, art: &'static Icon) -> Self {
        Self::new(key)
            .variant(Variant::Ghost)
            .size(Size::Icon)
            .name(name)
            .icon(art)
    }

    /// Text on the button, which also names it.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// `aria-label`, in place of what shows.
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn variant(mut self, variant: Variant) -> Self {
        self.variant = variant;
        self
    }

    pub fn size(mut self, size: Size) -> Self {
        self.size = size;
        self
    }

    /// An icon before the label, at the size's own icon size.
    pub fn icon(self, art: &'static Icon) -> Self {
        self.icon_stroke(art, 2.0)
    }

    /// [`Self::icon`] with a `stroke-[…]` of its own.
    pub fn icon_stroke(mut self, art: &'static Icon, stroke: f32) -> Self {
        self.icon = Some((art, stroke, None));
        self
    }

    /// Sets the size of the icon given before, as `size-*` on the svg does.
    pub fn icon_size(mut self, points: f32) -> Self {
        if let Some((_, _, size)) = &mut self.icon {
            *size = Some(points);
        }
        self
    }

    /// An icon after the label.
    pub fn end_icon(mut self, art: &'static Icon) -> Self {
        self.end_icon = Some((art, 2.0));
        self
    }

    /// Something of the caller's own before the label: a spinner, a mark. It
    /// counts as an icon for the padding.
    pub fn start(mut self, start: El) -> Self {
        self.start = Some(start);
        self
    }

    /// Something of the caller's own after the label, such as a count.
    pub fn end(mut self, end: El) -> Self {
        self.end = Some(end);
        self
    }

    /// Adds content after the label. It keeps its own colours.
    pub fn child(mut self, content: El) -> Self {
        self.content.push(content);
        self
    }

    /// The colour a ghost or outline button takes at rest: what `currentColor`
    /// is where it stands. The page's foreground unless said.
    pub fn ink(mut self, ink: Color) -> Self {
        self.ink = Some(ink);
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// AI does what the button of `Variant::Ai` asked for. Its light shows it, disabled or not.
    pub const fn working(mut self, working: bool) -> Self {
        self.working = working;
        self
    }

    /// Stays in the Tab order while disabled, so its tooltip can say why.
    pub fn focusable_when_disabled(mut self) -> Self {
        self.focusable_when_disabled = true;
        self
    }

    pub fn invalid(mut self, invalid: bool) -> Self {
        self.invalid = invalid;
        self
    }

    /// The button opens a popup of this kind: it looks held while `open`, and
    /// does not shrink on press.
    pub fn popup(mut self, kind: HasPopup, open: bool) -> Self {
        self.popup = Some((kind, open));
        self
    }

    /// `aria-expanded` for a button that discloses something in place.
    pub fn expanded(mut self, open: bool) -> Self {
        self.expanded = Some(open);
        self
    }

    /// Leaves out the shrinking on press, for buttons inside list rows.
    pub fn steady(mut self) -> Self {
        self.presses = false;
        self
    }

    /// Takes the width that is left, with its content in the middle.
    pub fn grow(mut self) -> Self {
        self.grow = true;
        self
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = Some(height);
        self
    }

    /// Corners of its own: top left, top right, bottom right, bottom left.
    pub fn corners(mut self, corners: [f32; 4]) -> Self {
        self.corners = Some(corners);
        self
    }

    /// Stands right after another button of a group, without a border between them.
    pub(crate) fn joined(mut self) -> Self {
        self.joined = true;
        self
    }

    /// `px-*` of its own, both sides.
    pub fn px(mut self, points: f32) -> Self {
        self.px = Some(points);
        self
    }

    /// `gap-*` between the button's parts.
    pub fn gap(mut self, points: f32) -> Self {
        self.gap = points;
        self
    }

    /// Lets the button be narrower than its label, which then ends in "…".
    pub fn truncate(mut self) -> Self {
        self.truncate = true;
        self
    }

    /// The key a popup finds its trigger by, in place of the button's own.
    pub(crate) fn keyed(mut self, key: String) -> Self {
        self.key = key;
        self
    }

    pub(crate) fn on_key(mut self, handler: KeyHandler) -> Self {
        self.key_down = Some(handler);
        self
    }

    pub fn font(mut self, font: TextStyle) -> Self {
        self.font = Some(font);
        self
    }

    pub fn on_press<M>(mut self, handler: impl IntoPressHandler<M>) -> Self {
        self.press = Some(handler.into_tx_handler());
        self
    }

    /// The button's visible box and what is in it, without behaviour: for
    /// triggers that a `rune_headless` builder wires itself.
    pub(crate) fn face(&mut self, look: Look) -> El {
        let theme = look.theme;
        let colours = paint(look, self.variant, self.ink.unwrap_or(theme.foreground));
        let open = self.expanded == Some(true) || matches!(self.popup, Some((_, true)));
        let curve = look.motion.css_transition(secs::DEFAULT);
        let height = self.height.unwrap_or(self.size.height());
        let corner = self.size.radius();

        let held = match (self.pressed, colours.open) {
            (Some(p), _) => Some((p.on, p.fill, p.hover, p.ink)),
            (None, Some((fill, ink))) if self.popup.is_some() || self.expanded.is_some() => {
                Some((open, fill, fill, ink))
            }
            _ => None,
        };
        let (ink, hover_ink) = match held {
            Some((true, _, _, ink)) => (ink, ink),
            _ => (colours.ink, colours.hover_ink),
        };
        let inked = |el: El| {
            let el = el.color(ink);
            if hover_ink == ink {
                el
            } else {
                el.group_color(hover_ink).group_motion(curve, curve)
            }
        };

        let leading = self.start.is_some() || self.icon.is_some();
        let trailing = self.end_icon.is_some();
        let mut inside: Vec<El> = Vec::new();
        inside.extend(self.start.take());
        if let Some((art, stroke, size)) = self.icon {
            let size = size.unwrap_or(self.size.icon());
            inside.push(inked(icons::stroke(art, size, stroke)));
        }
        if let Some(label) = &self.label {
            let label = inked(text(label.clone()).font(self.font.unwrap_or(self.size.font())));
            inside.push(match (self.variant, self.truncate) {
                (Variant::Link, _) => underlined(label, hover_ink),
                (_, true) => label.truncate().shrink().min_w(0.0),
                _ => label,
            });
        }
        inside.append(&mut self.content);
        inside.extend(self.end.take());
        if let Some((art, stroke)) = self.end_icon {
            inside.push(inked(icons::stroke(art, self.size.icon(), stroke)));
        }

        let still_hover = matches!(held, Some((true, ..)));
        let mut face = row()
            .key(self.key.clone())
            .h(height)
            .items_center()
            .justify_center()
            .gap(self.gap)
            .hover_group_pointer()
            .hover_motion(curve, curve);
        face = match self.corners {
            Some(corners) => face.corners(corners),
            None => face.radius(corner),
        };
        if self.size.square() {
            face = face.w(height);
        } else if let Some(px) = self.px {
            face = face.px(px + 1.0);
        } else {
            face = face
                .pl(self.size.padding(leading))
                .pr(self.size.padding(trailing));
        }
        if self.grow {
            face = face.grow(1.0).min_w(0.0);
        } else if self.truncate {
            face = face.shrink().min_w(0.0);
        }
        // A held button fades its colour in over the resting one, which has to
        // go for that; where both are opaque nobody can tell.
        let rest = if still_hover && colours.fill.a < 1.0 {
            Color::TRANSPARENT
        } else {
            colours.fill
        };
        let hover = if still_hover { rest } else { colours.hover };
        if rest != Color::TRANSPARENT || hover != Color::TRANSPARENT {
            let fill = el()
                .inert()
                .a11y_hidden()
                .fill(rest)
                .group_fill(hover)
                .group_motion(curve, curve);
            face = face.child(self.inside_border(fill));
        }
        if let Some((on, fill, hover, _)) = held {
            let mut layer = tint(look, 0.0, fill, on);
            if hover != fill {
                layer = layer.group_fill(hover).group_motion(curve, curve);
            }
            face = face.child(self.inside_border(layer));
        }
        if self.variant == Variant::Ai {
            let light = match (self.working, self.disabled) {
                (true, _) => AiLight::Working,
                (false, true) => AiLight::Off,
                (false, false) => AiLight::Resting,
            };
            face = face.child(ai_light(look, AiShape::Button(corner), light));
        }
        if self.invalid {
            face = face.box_shadow(ring_shadow(2.0, invalid_ring(look)));
        }
        if self.variant == Variant::Destructive {
            face = face.focus_ring(2.0, 0.0, theme.destructive);
        }
        let children = inside.into_iter().map(still);
        dimmed(
            look,
            face.children(children),
            self.disabled && !self.working,
        )
    }

    /// Lays a fill over the button up to its transparent 1-point border: `bg-clip-padding`.
    fn inside_border(&self, fill: El) -> El {
        let edge = Some(1.0);
        let left = if self.joined { Some(0.0) } else { edge };
        let fill = fill.pin(left, edge, edge, edge);
        match self.corners {
            Some(corners) => fill.corners(corners.map(|corner| (corner - 1.0).max(0.0))),
            None => fill.radius(self.size.radius() - 1.0),
        }
    }

    pub fn build(mut self, look: Look) -> El {
        let mut face = self.face(look);
        if self.presses && self.popup.is_none() && !self.disabled {
            face = press_scale(face, look.motion);
        }
        let mut button = rune_headless::Button::new(face);
        if let Some(name) = self.name.or(self.label) {
            button = button.label(name);
        }
        if let Some(description) = self.description {
            button = button.description(description);
        }
        if self.disabled {
            button = if self.focusable_when_disabled {
                button.aria_disabled(true)
            } else {
                button.disabled(true)
            };
        }
        if let Some((kind, open)) = self.popup {
            button = button.has_popup(kind).expanded(open);
        }
        if let Some(open) = self.expanded {
            button = button.expanded(open);
        }
        if let Some(press) = self.press {
            button = button.on_press(press);
        }
        let button = button.build();
        match self.key_down {
            Some(on_key) => button.chain_on_key_handler(on_key),
            None => button,
        }
    }
}

/// CSS `ring-N`, drawn whether or not the control has focus.
pub(crate) fn ring_shadow(width: f32, color: Color) -> rune::Shadow {
    rune::Shadow {
        x: 0.0,
        y: 0.0,
        blur: 0.0,
        spread: width,
        color,
        inset: false,
    }
}

/// `underline-offset-4 hover:underline`.
fn underlined(label: El, ink: Color) -> El {
    col().child(label).child(
        el().pin(Some(0.0), None, Some(0.0), Some(0.5))
            .h(1.0)
            .fill(ink)
            .group_opacity(0.0, 1.0)
            .group_motion(Anim::INSTANT, Anim::INSTANT)
            .a11y_hidden(),
    )
}
