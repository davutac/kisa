//! The list of stashes that opens from the titlebar, to go on with one or throw it away.

use super::stash::{self, Stash};
use crate::hotkeys::{self, Command};
use crate::scheduled::quiet::{Quiet, quiet_destructive};
use crate::ui::Ui;
use kisa_contracts::Draft;
use kisa_kit::icons::lucide::{ARCHIVE, TRASH_2};
use kisa_kit::paint::radius;
use kisa_kit::theme::pct;
use kisa_kit::ui::badge::count;
use kisa_kit::ui::button::{Button, Size, Variant};
use kisa_kit::ui::command::Command as List;
use kisa_kit::ui::kbd::key_words;
use kisa_kit::ui::picks::Pick;
use kisa_kit::ui::popover::Popover;
use kisa_kit::{Look, font};
use kisa_text::whitespace::collapse;
use rune::{Align, El, Tx, col, row, text};

const KEY: &str = "compose-stash";
const SEARCH: &str = "compose-stash-search";

fn state(ui: &mut Ui) -> &mut Stash {
    &mut ui.main_mut().compose.stash
}

/// `None` while there is nothing to choose from.
pub(super) fn view(ui: &Ui, look: Look, layer: &mut Vec<El>) -> Option<El> {
    let number = stash::available(ui).count();
    if number == 0 {
        return None;
    }
    let is_disabled = !stash::can_stash(ui);
    let command = Command::ComposerOpenStash;
    let trigger = Button::new(KEY)
        .label("Stash")
        .icon(&ARCHIVE)
        .variant(Variant::Secondary)
        .size(Size::Sm)
        .height(28.0)
        .end(count(look, number.to_string()))
        .disabled(is_disabled);
    let trigger = Popover::new(KEY, "Stash")
        .align(Align::End)
        .width(Some(320.0))
        .padding(0.0)
        .gap(0.0)
        .child(content(ui, look))
        .build(
            look,
            trigger,
            ui.main().compose.stash.is_open && !is_disabled,
            |ui: &mut Ui| &mut state(ui).is_open,
            layer,
        )
        // The field that is being written in gets the keyboard back.
        .preserve_focus_on_press(true)
        .on_pressing_change(|ui: &mut Ui, is_down, tx: &mut Tx| {
            if is_down && !state(ui).is_open {
                state(ui).back = tx.focused().map(str::to_owned);
            }
        });
    Some(hotkeys::help(ui, trigger, command.label(), command, None))
}

struct Row {
    subject: String,
    preview: String,
    recipient: String,
    account: String,
}

impl Row {
    fn of(draft: &Draft) -> Self {
        let input = &draft.input;
        let or = |words: Option<&str>, none: &str| words.unwrap_or(none).to_owned();
        let subject = Some(input.subject.trim()).filter(|subject| !subject.is_empty());
        let account = input.account_id.as_ref().map(|id| id.as_str());
        Self {
            subject: or(subject, "No subject"),
            preview: collapse(input.body.text.trim()),
            recipient: or(input.to.first().map(String::as_str), "No recipient"),
            account: or(account, "No account"),
        }
    }

    /// What was typed is in one of its texts, or its letters are, in their order.
    fn fits(&self, query: &str) -> bool {
        let query = query.trim().to_lowercase();
        let texts = [&self.subject, &self.preview, &self.recipient, &self.account];
        texts.into_iter().any(|text| {
            let text = text.to_lowercase();
            let mut letters = text.chars();
            text.contains(&query)
                || query
                    .chars()
                    .filter(|letter| !letter.is_whitespace())
                    .all(|letter| letters.any(|other| other == letter))
        })
    }
}

fn content(ui: &Ui, look: Look) -> El {
    let picker = &ui.main().compose.stash.picker;
    let shows_account = ui.data.accounts.all().len() > 1;
    let has_key = !hotkeys::hint(ui, Command::ComposerDiscard).is_empty();
    let dates = ui.clock.dates();
    let rows = stash::available(ui)
        .map(|draft| (draft, Row::of(draft)))
        .filter(|(_, row)| row.fits(&picker.query.text))
        .map(|(draft, row)| {
            let id = draft.input.id.clone();
            let mut details = row.recipient.clone();
            if shows_account || draft.input.account_id.is_none() {
                details = format!("{details} · {}", row.account);
            }
            details = format!("{details} · {}", dates.date_time(draft.updated_at));
            let discarded = id.clone();
            Pick::new(id.to_string(), row.subject.clone())
                .content(move |look, is_lit| {
                    let id = discarded.clone();
                    let discard = move |ui: &mut Ui, tx: &mut Tx| {
                        stash::close_picker(ui, tx);
                        stash::discard(ui, id.clone());
                    };
                    vec![
                        words(look, &row, &details, is_lit),
                        trash(look, &row.subject, is_lit, has_key, discard),
                    ]
                })
                .shape(|row| row.py(6.0).pr(6.0).hover_group())
                .on_choose(move |ui: &mut Ui, tx| stash::open(ui, &id, tx))
        });
    let list = List::new(SEARCH, "Search stashes")
        .placeholder("Search stashes")
        .empty("No stash answers to that name.")
        .picks(rows)
        .on_escape(|ui: &mut Ui, tx| stash::close_picker(ui, tx))
        // Taken here for the lit stash, so that it does not discard the email in the form too.
        .on_key(|ui: &mut Ui, event, lit, tx| {
            if !hotkeys::is_pressed(ui, Command::ComposerDiscard, event, tx) {
                return false;
            }
            let id = stash::available(ui)
                .map(|draft| draft.input.id.clone())
                .find(|id| Some(id.as_str()) == lit);
            if let Some(id) = id {
                stash::close_picker(ui, tx);
                stash::discard(ui, id);
            }
            true
        })
        .build(look, picker, |ui: &mut Ui| &mut state(ui).picker);
    col()
        .items_stretch()
        // It starts anew each time it opens, also from its button.
        .on_mount(|ui: &mut Ui, _: &mut Tx| {
            let picker = &mut state(ui).picker;
            if !picker.query.text.is_empty() {
                picker.clear();
            }
        })
        .child(list)
        .child(keys(ui, look))
}

fn words(look: Look, row: &Row, details: &str, is_lit: bool) -> El {
    let theme = look.theme;
    let line = |words: &str| text(words.to_owned()).truncate().min_w(0.0).a11y_hidden();
    let ink = if is_lit {
        theme.accent_foreground
    } else {
        theme.popover_foreground
    };
    let subject = line(&row.subject)
        .font(font::medium(font::XS_RELAXED))
        .color(ink);
    let preview = (!row.preview.is_empty()).then(|| {
        line(&row.preview)
            .font(font::XS)
            .color(pct(theme.foreground, 0.8))
    });
    col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .items_stretch()
        .gap(2.0)
        .child(subject)
        .children(preview)
        .child(line(details).font(font::XS).color(theme.muted_foreground))
}

/// It shows on the lit row. With the command's key at hand Tab passes it.
fn trash(
    look: Look,
    subject: &str,
    is_lit: bool,
    has_key: bool,
    discard: impl Fn(&mut Ui, &mut Tx) + 'static,
) -> El {
    let name = format!("Discard stash: {subject}");
    let quiet = Quiet {
        ink: look.theme.muted_foreground,
        icon: 14.0,
        edge: 0.0,
        radius: radius::MD,
    };
    let button = quiet_destructive(look, "stash-trash".to_owned(), name, &TRASH_2, &quiet)
        .on_press(discard)
        .build(look)
        .size(24.0, 24.0)
        .focusable(!has_key)
        .help("Discard stash");
    row()
        .group_opacity(if is_lit { 1.0 } else { 0.0 }, 1.0)
        .child(button)
}

/// The keys of the list, along its end.
fn keys(ui: &Ui, look: Look) -> El {
    let theme = look.theme;
    let discard = hotkeys::hint(ui, Command::ComposerDiscard);
    let hints = [
        Some("↑↓ navigate".to_owned()),
        Some("↵ open".to_owned()),
        discard.first().map(|key| format!("{key} discard")),
        Some("esc close".to_owned()),
    ];
    let hints = hints
        .into_iter()
        .flatten()
        .map(|hint| key_words(look, &hint, font::px(10.0, 13.333)));
    row()
        // Inside the padding of the list.
        .mx(4.0)
        .mt(-4.0)
        .mb(4.0)
        .px(12.0)
        .py(8.0)
        .gap(12.0)
        .fill(theme.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], pct(theme.border, 0.4))
        .border_layout()
        .children(hints)
}
