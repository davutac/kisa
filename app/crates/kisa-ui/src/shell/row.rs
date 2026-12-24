//! One destination in the sidebar, and what its rows are made of.

use super::tip::{self, Tip};
use crate::hotkeys::{self, Command};
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::LabelColor;
use kisa_kit::collapse::collapsible_height;
use kisa_kit::icons::{self, lucide::CHEVRON_RIGHT};
use kisa_kit::island::{entrance, fade};
use kisa_kit::motion::{TW, press_scale, secs};
use kisa_kit::paint::radius;
use kisa_kit::theme::pct;
use kisa_kit::ui::badge;
use kisa_kit::ui::kbd::kbd;
use kisa_kit::{Look, Theme, font};
use rune::{Color, Current, Cx, El, Icon, Side, Transition, Tx, col, el, memo, row, text};

pub const HEIGHT: f32 = 32.0;
/// Between two rows.
pub const GAP: f32 = 2.0;
/// Between a row's edge, which is one point of clear border, and its icon.
pub const INSET: f32 = 8.0;
/// Between what stands in a row.
const BESIDE: f32 = 10.0;
/// The icons of rows below an account stand this far in.
pub const NESTED: f32 = 28.0;
/// A row's tooltip clears the sidebar's edge and its resize handle.
const TIP_GAP: f32 = 10.0;
/// What makes room for the star at the end of a label's row.
const STAR_ROOM: f32 = 24.0;

pub enum Art {
    Icon(&'static Icon),
    /// In a colour that hovering does not change.
    Coloured(&'static Icon, Color),
    /// Something else is drawn over the icon's place.
    None,
}

impl Art {
    /// Icons are constants, so where one lies tells it from the others.
    fn stamp(&self) -> (Option<usize>, Option<Color>) {
        let place = |icon: &'static Icon| Some(std::ptr::from_ref(icon).addr());
        match self {
            Self::Icon(icon) => (place(icon), None),
            Self::Coloured(icon, color) => (place(icon), Some(*color)),
            Self::None => (None, None),
        }
    }
}

/// What a row ends with.
#[derive(Hash)]
pub enum Trailing {
    /// How many conversations are unread. Nothing for none.
    Unread(u64),
    /// How much scheduled mail needs the user. Nothing for none.
    Attention(u32),
    /// Whether what the row discloses is open.
    Chevron(bool),
    /// The account of a label that others have too.
    Account(String),
}

impl Trailing {
    /// Keyed, or the chevron would hand its turn to a badge that goes away beside it.
    fn view(self, look: Look) -> Option<El> {
        let fades = |key: &str, badge: El| {
            let curve = look.motion.css_transition(secs::DEFAULT);
            fade(row().key(key.to_owned()), curve, badge)
        };
        match self {
            Self::Unread(count) => Some(fades("unread", unread_badge(look, count)?)),
            Self::Attention(count) => Some(fades("attention", attention_badge(look.theme, count)?)),
            Self::Chevron(is_expanded) => Some(chevron(look, is_expanded).key("chevron")),
            Self::Account(name) => Some(
                text(name)
                    .font(font::sized(11.0, font::leading::NORMAL))
                    .color(look.theme.muted_foreground)
                    .truncate()
                    .max_w(80.0),
            ),
        }
    }
}

/// What lights a row up while the pointer is over it.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum LitBy {
    Row,
    /// The nearest hover group around it, which also holds the account's handle.
    Parent,
}

pub struct Row {
    key: String,
    label: String,
    name: Option<String>,
    art: Art,
    inset: f32,
    is_current: bool,
    command: Option<Command>,
    details: Option<Vec<String>>,
    trailing: Vec<Trailing>,
    is_expanded: Option<bool>,
    is_busy: bool,
    /// The star at its end shows now, or does not; `None` has no star.
    has_star: Option<bool>,
    lit_by: LitBy,
}

impl Row {
    pub fn new(key: impl Into<String>, label: impl Into<String>, art: Art) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            name: None,
            art,
            inset: INSET,
            is_current: false,
            command: None,
            details: None,
            trailing: Vec::new(),
            is_expanded: None,
            is_busy: false,
            has_star: None,
            lit_by: LitBy::Row,
        }
    }

    /// Read out in place of the label, which leaves out what the row shows besides it.
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    pub fn inset(mut self, points: f32) -> Self {
        self.inset = points;
        self
    }

    pub fn current(mut self, is_current: bool) -> Self {
        self.is_current = is_current;
        self
    }

    pub fn command(mut self, command: Option<Command>) -> Self {
        self.command = command;
        self
    }

    /// Lines of its tooltip under the label. A row with neither these nor a command has no tooltip.
    pub fn details(mut self, lines: Vec<String>) -> Self {
        self.details = Some(lines);
        self
    }

    pub fn trailing(mut self, part: Trailing) -> Self {
        self.trailing.push(part);
        self
    }

    pub fn expanded(mut self, is_expanded: bool) -> Self {
        self.is_expanded = Some(is_expanded);
        self
    }

    pub fn busy(mut self, is_busy: bool) -> Self {
        self.is_busy = is_busy;
        self
    }

    pub fn star(mut self, is_shown: bool) -> Self {
        self.has_star = Some(is_shown);
        self
    }

    pub fn lit_by(mut self, lit_by: LitBy) -> Self {
        self.lit_by = lit_by;
        self
    }

    /// See [`view`](Self::view) for what `on_press` may go by.
    pub fn build(
        self,
        ui: &Ui,
        look: Look,
        layer: &mut Vec<El>,
        on_press: impl Fn(&mut Ui, &mut Tx) + 'static,
    ) -> El {
        self.show_tip(ui, look, layer);
        self.view(ui, look, on_press)
    }

    fn has_tip(&self) -> bool {
        self.command.is_some() || self.details.is_some()
    }

    /// Puts the row's tooltip on `layer` if it is the open one.
    pub fn show_tip(&self, ui: &Ui, look: Look, layer: &mut Vec<El>) {
        if !self.has_tip() || ui.main().shell.tips.open() != Some(self.key.as_str()) {
            return;
        }
        let mut tip = Tip::new(Side::Right, self.label.as_str())
            .gap(TIP_GAP)
            .details(self.details.clone().unwrap_or_default());
        if let Some(command) = self.command {
            tip = tip.command(command);
        }
        tip.show(ui, look, layer, &self.key);
    }

    /// The row without its tooltip. It is kept from the build before while nothing it shows has
    /// changed. `on_press` is kept with it, so it may go by nothing but the row's key and name.
    pub fn view(self, ui: &Ui, look: Look, on_press: impl Fn(&mut Ui, &mut Tx) + 'static) -> El {
        let has_tip = self.has_tip();
        // While Mod is held a row shows its keys in place of what it ends with, so that a long
        // address keeps its width.
        let hint = self
            .command
            .filter(|_| hotkeys::hints_revealed(ui, MAIN))
            .and_then(|command| hotkeys::mod_hint(ui, command));

        let version = rune::memo::hash_of(&(
            (look.stamp(), &self.label, &self.name, self.art.stamp()),
            (self.inset.to_bits(), self.is_current, &hint, has_tip),
            (&self.trailing, self.is_expanded, self.is_busy),
            (self.has_star, self.lit_by),
        ));
        memo(self.key.clone(), version, || {
            let key = self.key.clone();
            let button = self.button(look, hint, on_press);
            if has_tip {
                tip::listen(&key, button)
            } else {
                button
            }
        })
    }

    fn button(
        self,
        look: Look,
        hint: Option<String>,
        on_press: impl Fn(&mut Ui, &mut Tx) + 'static,
    ) -> El {
        let theme = look.theme;
        let curve = look.motion.css_transition(secs::DEFAULT);
        let (rest, lit, ink) = if self.is_current {
            let lit = theme.pick(theme.sidebar_accent, pct(theme.muted, 0.5));
            (theme.sidebar_accent, lit, theme.sidebar_accent_foreground)
        } else {
            let lit = theme.pick(pct(theme.sidebar_accent, 0.65), pct(theme.muted, 0.5));
            (Color::TRANSPARENT, lit, theme.sidebar_foreground)
        };
        let inked = |el: El| {
            el.color(ink)
                .group_color(theme.sidebar_accent_foreground)
                .group_motion(curve, curve)
        };

        let art = match self.art {
            Art::Icon(art) => inked(icons::stroke(art, 16.0, 2.0)),
            Art::Coloured(art, color) => icons::stroke(art, 16.0, 2.0).color(color),
            Art::None => el().size(16.0, 16.0),
        };
        let style = font::sized(13.0, font::leading::NORMAL);
        let style = if self.is_current {
            font::medium(style)
        } else {
            style
        };
        let label = inked(text(self.label.clone()).font(style))
            .truncate()
            .grow(1.0)
            .shrink()
            .min_w(0.0);

        let trailing = match hint {
            Some(hint) => vec![entrance(
                el().key("hint").a11y_hidden(),
                Transition::opacity(),
                look.motion.css_safe(secs::DEFAULT, TW),
                kbd(look, hint),
            )],
            None => {
                let parts = self.trailing.into_iter();
                let parts: Vec<El> = parts.filter_map(|part| part.view(look)).collect();
                // It stays without any, or the last badge would go at once. Then it takes back the
                // gap before it.
                let back = if parts.is_empty() { -BESIDE } else { 0.0 };
                vec![
                    row()
                        .key("trailing")
                        .items_center()
                        .gap(BESIDE)
                        .ml(back)
                        // A badge that is there with the row, or again after its keys, does not fade.
                        .mount_whole()
                        .children(parts),
                ]
            }
        };

        let content = row()
            .grow(1.0)
            .min_w(0.0)
            .items_center()
            .gap(BESIDE)
            .child(art)
            .child(label)
            .children(trailing);
        let mut face = row()
            .key(self.key.clone())
            .w_full()
            .h(HEIGHT)
            .pl(self.inset + 1.0)
            .pr(INSET + 1.0)
            .items_center()
            .radius(radius::MD)
            // The clear border around a button is outside its fill.
            .child(
                el().pin(Some(1.0), Some(1.0), Some(1.0), Some(1.0))
                    .radius(radius::MD - 1.0)
                    .fill(rest)
                    .group_fill(lit)
                    .group_motion(curve, curve),
            )
            .child(content);
        if let Some(is_shown) = self.has_star {
            let room = if is_shown { STAR_ROOM } else { 0.0 };
            face = face.child(el().animated_changes().animated_width(room, curve));
        }
        if self.lit_by == LitBy::Row {
            face = face.hover_group_pointer();
        }
        if self.is_current {
            face = face.current(Current::Page);
        }
        if self.is_busy {
            face = face.busy(true);
        }

        let mut button = rune_headless::Button::new(press_scale(face, look.motion))
            .label(self.name.unwrap_or_else(|| self.label.clone()));
        if let Some(is_expanded) = self.is_expanded {
            button = button.expanded(is_expanded);
        }
        button.on_press(on_press).build()
    }
}

// ---------------------------------------------------------------- Counts

/// `None` for nothing. The badge is not read out: the row's name has the exact number.
fn unread_badge(look: Look, count: u64) -> Option<El> {
    (count > 0).then(|| badge::count(look, capped(count)).a11y_hidden())
}

/// Scheduled mail that needs the user.
fn attention_badge(theme: &Theme, count: u32) -> Option<El> {
    (count > 0).then(|| {
        row()
            .h(16.0)
            .min_w(16.0)
            .px(5.0)
            .radius(8.0)
            .items_center()
            .justify_center()
            .fill(theme.destructive)
            .child(
                text(capped(count.into()))
                    .font(font::tabular(font::medium(font::sized(
                        10.0,
                        font::leading::RELAXED,
                    ))))
                    .color(theme.destructive_foreground),
            )
            .a11y_hidden()
    })
}

fn capped(count: u64) -> String {
    if count > 99 {
        "99+".to_owned()
    } else {
        count.to_string()
    }
}

/// `name`, and how many conversations in it are unread.
pub fn with_unread(name: String, count: u64) -> String {
    if count == 0 {
        name
    } else {
        format!("{name}, {count} unread")
    }
}

// ---------------------------------------------------------------- Disclosure

fn chevron(look: Look, is_expanded: bool) -> El {
    let turn = if is_expanded {
        std::f32::consts::FRAC_PI_2
    } else {
        0.0
    };
    icons::stroke(&CHEVRON_RIGHT, 14.0, 2.0)
        .color(look.theme.muted_foreground)
        .animated_changes()
        .rotate(turn)
        .rotate_motion(look.motion.css_transition(secs::DEFAULT))
        .a11y_hidden()
}

/// What a row discloses, directly under it. `rows` is called only while some of it can be seen: an
/// account may have hundreds of labels. It clips two points outside its rows, which leaves room for
/// their focus rings.
pub fn panel(
    look: Look,
    cx: &mut Cx<Ui>,
    key: &str,
    is_open: bool,
    rows: impl FnOnce(&mut Cx<Ui>) -> Vec<El>,
) -> El {
    let is_seen = is_open
        || cx
            .window_layout_with(key, |rect| rect[3] > 0.0)
            .unwrap_or(false);
    let content = col().w_full().items_stretch().padding(2.0).gap(GAP);
    let content = if is_seen {
        content.children(rows(cx))
    } else {
        content
    };
    let anim = look.motion.css_safe(secs::DEFAULT, TW);
    col()
        .items_stretch()
        .mx(-2.0)
        .child(collapsible_height(is_open, anim, content.role("list")).key(key.to_owned()))
}

/// A label's own colour on its icon.
pub fn label_color(color: Option<&LabelColor>) -> Option<Color> {
    rune::hex(&color?.background)
}
