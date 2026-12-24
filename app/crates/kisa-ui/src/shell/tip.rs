//! The shell's tooltips.
//!
//! Rune's own (`El::help`) writes one text in one ink and shows a command's keys without the "or"
//! between them. These hold whatever is put in them, stand where they are told to, and close the
//! moment their control is pressed, so that they do not lie over what the press opens.

use std::cell::Cell;

use crate::hotkeys::{self, Command};
use crate::ui::Ui;
use crate::windows::{MAIN, WindowId};
use kisa_kit::font;
use kisa_kit::paint::radius;
use kisa_kit::popup::popup_shell;
use kisa_kit::theme::pct;
use kisa_kit::{Look, Theme};
use rune::{Align, El, Side, Tx, col, el, row, text};

/// How far a tooltip stands from its control, except beside the sidebar.
const GAP: f32 = 4.0;
const WIDEST: f32 = 320.0;
const ARROW: f32 = 10.0;
/// How deep the middle of the arrow lies in the box.
const ARROW_DEPTH: f32 = 2.0;

/// Which tooltip is open, by the key of its control. There is never more than one.
#[derive(Default)]
pub struct Tips {
    open: Option<String>,
    /// It was pressed, and shows no tooltip until the pointer or the focus comes anew.
    is_pressed: bool,
    /// Whether the open one's control was in the page as last built.
    is_drawn: Cell<bool>,
    /// The open one's control went away.
    is_gone: Cell<bool>,
}

impl Tips {
    /// Before every build of the page. A control that has gone away says nothing of the pointer
    /// leaving it, and without this its tooltip would be open when it comes back.
    pub fn begin_page(&self) {
        if !self.is_drawn.replace(false) {
            self.is_gone.set(true);
        }
    }

    fn show(&mut self, key: &str) {
        self.open = Some(key.to_owned());
        self.is_pressed = false;
        self.is_drawn.set(true);
        self.is_gone.set(false);
    }

    /// Returns whether it was open.
    fn hide(&mut self, key: &str) -> bool {
        let was_open = self.open.as_deref() == Some(key);
        if was_open {
            self.open = None;
        }
        was_open
    }

    /// Returns whether that closed an open one.
    fn press(&mut self, key: &str) -> bool {
        let closes = self.open.as_deref() == Some(key) && !self.is_pressed;
        self.is_pressed |= closes;
        closes
    }

    /// The key of the control whose tooltip is open.
    pub fn open(&self) -> Option<&str> {
        self.open.as_deref().filter(|_| !self.is_gone.get())
    }

    pub fn is_open(&self) -> bool {
        self.open().is_some()
    }

    pub fn close(&mut self) {
        self.open = None;
    }

    #[cfg(feature = "scenes")]
    pub fn show_for_scene(&mut self, key: &str) {
        self.show(key);
    }
}

/// Only the main window has the shell tooltip layer. Separate conversation windows
/// use Rune's help with the same label and shortcuts.
#[expect(
    clippy::too_many_arguments,
    reason = "a control, its place and its words"
)]
pub(crate) fn conversation_tip(
    ui: &Ui,
    win: WindowId,
    look: Look,
    layer: &mut Vec<El>,
    key: &str,
    control: El,
    words: &str,
    command: Option<Command>,
) -> El {
    if win == MAIN {
        return Tip::new(Side::Bottom, words)
            .also(command)
            .on(ui, look, layer, key, control);
    }
    let control = match command {
        Some(command) => hotkeys::help(ui, control, words, command, None),
        None => control.help(words),
    };
    control.help_side(Side::Bottom)
}

pub struct Tip {
    side: Side,
    gap: f32,
    content: Content,
}

enum Content {
    Text {
        label: String,
        /// Whose keys show. A control that does one of two things may have a second.
        commands: Vec<Command>,
        /// Lines under the label, quieter than it.
        details: Vec<String>,
    },
    /// The caller's own, and its width. It is built only while it shows.
    Own(f32, fn(&Ui, Look) -> El),
}

impl Tip {
    pub fn new(side: Side, label: impl Into<String>) -> Self {
        Self {
            side,
            gap: GAP,
            content: Content::Text {
                label: label.into(),
                commands: Vec::new(),
                details: Vec::new(),
            },
        }
    }

    pub fn own(side: Side, width: f32, draw: fn(&Ui, Look) -> El) -> Self {
        Self {
            side,
            gap: GAP,
            content: Content::Own(width, draw),
        }
    }

    /// Shows the command's keys after the label.
    pub fn command(mut self, shown: Command) -> Self {
        if let Content::Text { commands, .. } = &mut self.content {
            commands.push(shown);
        }
        self
    }

    /// Shows a second command's keys, if there is one, after the first's.
    pub fn also(self, shown: Option<Command>) -> Self {
        match shown {
            Some(shown) => self.command(shown),
            None => self,
        }
    }

    pub fn details(mut self, lines: Vec<String>) -> Self {
        if let Content::Text { details, .. } = &mut self.content {
            *details = lines;
        }
        self
    }

    pub fn gap(mut self, points: f32) -> Self {
        self.gap = points;
        self
    }

    /// Gives `control`, which is keyed `key`, this tooltip. The open one goes on `layer`.
    pub fn on(self, ui: &Ui, look: Look, layer: &mut Vec<El>, key: &str, control: El) -> El {
        self.show(ui, look, layer, key);
        listen(key, control)
    }

    /// Puts it on `layer` if it is the open one. By itself for a control that is kept between builds,
    /// which [`listen`]s inside what is kept.
    pub fn show(self, ui: &Ui, look: Look, layer: &mut Vec<El>, key: &str) {
        let tips = &ui.main().shell.tips;
        if tips.open() == Some(key) {
            tips.is_drawn.set(true);
            self.build(ui, look, layer, key, tips.is_pressed);
        }
    }
    fn build(self, ui: &Ui, look: Look, layer: &mut Vec<El>, key: &str, is_pressed: bool) {
        let theme = look.theme;
        let (side, gap) = (self.side, self.gap);
        let panel = match self.content {
            Content::Text {
                label,
                commands,
                details,
            } => {
                let hints: Vec<String> = commands
                    .into_iter()
                    .flat_map(|command| hotkeys::hint(ui, command))
                    .collect();
                let right = if hints.is_empty() { 12.0 } else { 6.0 };
                let line = row()
                    .items_center()
                    .gap(8.0)
                    .child(words(theme, label).shrink().min_w(0.0));
                let line = if hints.is_empty() {
                    line
                } else {
                    line.child(keys(theme, hints))
                };
                let details = details
                    .into_iter()
                    .map(|detail| words(theme, detail).opacity(0.7));
                col()
                    .items_start()
                    .gap(4.0)
                    .max_w(WIDEST)
                    .py(6.0)
                    .pl(12.0)
                    .pr(right)
                    .child(line)
                    .children(details)
            }
            Content::Own(width, draw) => draw(ui, look).w(width),
        };
        // Pressed, it is gone at once: what fades out after it is already invisible.
        let seen = if is_pressed { 0.0 } else { 1.0 };
        let panel = panel
            .role("tooltip")
            .radius(radius::MD)
            .fill(theme.foreground)
            .opacity(seen);

        // By itself, since it points at the control where the window's edge pushes the box aside.
        let square = el()
            .size(ARROW, ARROW)
            .radius(2.0)
            .fill(theme.foreground)
            .rotate(std::f32::consts::FRAC_PI_4)
            .opacity(seen);
        layer.push(
            popup_shell(look, side, Align::Center, square)
                .key(format!("{key}-tip-arrow"))
                .inert()
                .a11y_hidden()
                .anchored(key, side, Align::Center, gap + ARROW_DEPTH - ARROW / 2.0)
                .anchored_flip(false),
        );
        layer.push(
            popup_shell(look, side, Align::Center, panel)
                .key(format!("{key}-tip"))
                .inert()
                .anchored(key, side, Align::Center, gap)
                .anchored_flip(false),
        );
    }
}

/// Opens and closes the tooltip of `control`, which is keyed `key`.
pub fn listen(key: &str, control: El) -> El {
    let (hovered, focused, pressed) = (key.to_owned(), key.to_owned(), key.to_owned());
    control
        .on_hover_change(move |ui: &mut Ui, inside, tx: &mut Tx| {
            let tips = &mut ui.main_mut().shell.tips;
            if inside {
                tips.show(&hovered);
            } else if !tips.hide(&hovered) {
                tx.live_only();
            }
        })
        .on_focus_change(move |ui: &mut Ui, inside, tx: &mut Tx| {
            let tips = &mut ui.main_mut().shell.tips;
            if inside && tx.focus_visible() {
                tips.show(&focused);
            } else if inside || !tips.hide(&focused) {
                tx.live_only();
            }
        })
        .on_pressing_change(move |ui: &mut Ui, down, tx: &mut Tx| {
            if !(down && ui.main_mut().shell.tips.press(&pressed)) {
                tx.live_only();
            }
        })
}

fn words(theme: &Theme, words: String) -> El {
    text(words).font(font::XS).color(theme.background).wrap()
}

/// A command's keys as caps with "or" between them.
fn keys(theme: &Theme, hints: Vec<String>) -> El {
    let caps = hints.into_iter().enumerate().map(|(at, hint)| {
        let cap = row()
            .h(20.0)
            .min_w(20.0)
            .px(4.0)
            .radius(radius::SM)
            .items_center()
            .justify_center()
            .fill(pct(theme.background, theme.pick(0.2, 0.1)))
            .child(
                text(hint)
                    .font(font::medium(font::sized(10.0, font::leading::XS)))
                    .color(theme.background),
            );
        let one = row().items_center().gap(4.0);
        let one = if at > 0 {
            one.child(
                text("or")
                    .font(font::XS)
                    .color(theme.background)
                    .opacity(0.75)
                    .ml(2.0),
            )
        } else {
            one
        };
        one.child(cap)
    });
    row().items_center().gap(2.0).children(caps).a11y_hidden()
}
