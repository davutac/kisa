//! What both steps share: the surface, its title strip, the heading, the part
//! that scrolls and the row of buttons.

use kisa_kit::island::{entrance, still};
use kisa_kit::motion::{Mode, secs};
use kisa_kit::ui::scroll_area::{BarLook, ScrollBar, scroll_area};
use kisa_kit::{Look, font};
use rune::{El, ScrollSpec, Transition, col, el, row, text};

/// The app's title bar height, on every platform.
const TITLEBAR: f32 = 42.0;
/// Room around an editor scrolled into view, for its box and ring.
const SCROLL_MARGIN: f32 = 16.0;

/// How the host shows the surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presentation {
    /// Without a title strip: a macOS sheet, or a panel in the main window.
    Sheet,
    /// With a strip to drag the window by, behind its controls.
    Window,
}

/// Which way a step was reached, which is the side it eases in from.
#[derive(Clone, Copy)]
pub(super) enum Entry {
    /// It is what the surface opened with.
    Opened,
    Forward,
    Back,
}

pub(super) struct Step<'a> {
    /// The key of its scroller, different for each step.
    pub key: &'static str,
    pub entry: Entry,
    pub title: String,
    pub description: String,
    pub content: Vec<El>,
    pub footer: Vec<El>,
    pub busy: bool,
    pub bar: &'a ScrollBar,
}

/// Around either step: the title strip, then the step.
pub(super) fn surface(look: Look, presentation: Presentation, step: El) -> El {
    let surface = col()
        .key("account-setup")
        .role("main")
        .w_full()
        .h_full()
        .fill(look.theme.background);
    match presentation {
        Presentation::Sheet => surface.child(step),
        Presentation::Window => surface
            .child(el().w_full().h(TITLEBAR).window_drag())
            .child(step),
    }
}

impl Step<'_> {
    pub fn build(self, look: Look, presentation: Presentation) -> El {
        let theme = look.theme;
        let header = col()
            .gap(4.0)
            .mb(20.0)
            .child(
                text(self.title)
                    .font(font::medium(font::BASE))
                    .color(theme.foreground)
                    .role("heading"),
            )
            .child(
                text(self.description)
                    .font(font::XS_RELAXED)
                    .color(theme.muted_foreground)
                    .wrap(),
            );
        // A sheet has no title strip above, so it pads like its sides.
        let top = match presentation {
            Presentation::Sheet => 24.0,
            Presentation::Window => 8.0,
        };
        let page = col()
            .key(self.key)
            .scroll(ScrollSpec::default())
            .scroll_margin(SCROLL_MARGIN)
            .px(24.0)
            .pt(top)
            .pb(16.0)
            .child(header)
            .children(self.content);
        let page = scroll_area(look, self.key, self.bar, BarLook::Plain, page).grow(1.0);

        let shell = col()
            .key(format!("{}-step", self.key))
            .w_full()
            .grow(1.0)
            .min_h(0.0);
        let page = match self.entry {
            Entry::Opened => shell.child(still(page)),
            Entry::Forward => easing_in(look, shell, (8.0, 0.0), page),
            Entry::Back => easing_in(look, shell, (-8.0, 0.0), page),
        };

        col()
            .role("form")
            .busy(self.busy)
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(page)
            .child(el().w_full().h(1.0).fill(theme.border))
            .child(
                row()
                    .key("account-setup-footer")
                    .w_full()
                    .items_center()
                    .justify_end()
                    .gap(8.0)
                    .px(24.0)
                    .py(12.0)
                    .children(self.footer),
            )
    }
}

/// `starting:` on a side, 150 ms: it travels and fades, or only fades when the
/// system asks for reduced motion.
pub(super) fn easing_in(look: Look, shell: El, from: (f32, f32), content: El) -> El {
    let fade = Transition::opacity();
    let insertion = if look.motion.mode == Mode::Full {
        Transition::offset(from.0, from.1).combined(fade)
    } else {
        fade
    };
    entrance(
        shell,
        insertion,
        look.motion.css_transition(secs::DEFAULT),
        content,
    )
}
