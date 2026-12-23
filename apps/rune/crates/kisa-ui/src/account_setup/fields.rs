//! A labelled control, and the text under it that may end in a link.

use kisa_kit::ui::field::{field_description, field_label};
use kisa_kit::{Look, font};
use kisa_shared::mail_servers::ACCOUNT_SETUP_HELP_URLS;
use rune::{El, Link, LinkPaint, TextDecoration, Tx, col, text};

/// Help under a control.
pub(super) struct Note {
    text: String,
    link: Option<(std::ops::Range<usize>, &'static str)>,
}

impl Note {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            link: None,
        }
    }

    /// Ends with a link to one of the providers' help pages.
    pub fn with_link(text: &str, link: &str, url: &'static str) -> Self {
        let text = format!("{text} {link}");
        let from = text.len() - link.len();
        Self {
            link: Some((from..text.len(), url)),
            text,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    fn view<S: 'static>(self, look: Look) -> El {
        let Some((range, url)) = self.link else {
            return field_description(look, self.text);
        };
        let primary = look.theme.primary;
        text(self.text)
            .font(font::sized(12.0, font::leading::NORMAL))
            .color(look.theme.muted_foreground)
            .wrap()
            // 4 points under the baseline: Rune counts from the font's own
            // position, which is one point lower.
            .text_decoration(TextDecoration::underline(range.clone()).offset(3.0))
            .link(
                Link::new(range, url)
                    .href(url)
                    .hover(LinkPaint::new().color(primary).underline(primary)),
            )
            .on_link(open_help::<S>)
    }
}

/// The providers' help pages are the only ones this surface may open.
fn open_help<S>(_: &mut S, url: &str, tx: &mut Tx) {
    if ACCOUNT_SETUP_HELP_URLS.contains(&url) {
        // Nothing to say when the system has no browser: the page is an aside.
        let _ = tx.open_url(url);
    }
}

/// `Field`: a label, its control and help under it, all of it the colour of a
/// mistake while the control holds one.
pub(super) fn labelled<S: 'static>(
    look: Look,
    label: &str,
    invalid: bool,
    control: El,
    note: Option<Note>,
) -> El {
    let mut label = field_label(look, label).a11y_hidden();
    if invalid {
        label = label.color(look.theme.destructive);
    }
    col()
        .w_full()
        .gap(8.0)
        .child(label)
        .child(control)
        .children(note.map(|note| note.view::<S>(look)))
}
