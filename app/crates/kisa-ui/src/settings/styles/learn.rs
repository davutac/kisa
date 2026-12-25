//! The dialog that learns from sent mail: a new style that the user describes, or how the user writes
//! in the ones that Kisa came with. It says what is read before it is.

use super::super::rows::{FieldLook, field};
use super::{Open, editor, styles};
use crate::data::writing_styles as data;
use crate::shell;
use crate::ui::Ui;
use kisa_contracts::{
    AccountId, MAX_STYLE_DESCRIPTION_LENGTH, MAX_STYLE_EMAILS, Reply, SentMailCount, StyleLesson,
    WritingStyle,
};
use kisa_kit::icons::lucide::SPARKLES;
use kisa_kit::spinner::spinner;
use kisa_kit::ui::button::{Button, Variant};
use kisa_kit::ui::checkbox::Checkbox;
use kisa_kit::ui::dialog::{Dialog, dialog_description};
use kisa_kit::ui::field::{Field, field_error, field_label};
use kisa_kit::ui::input::Input;
use kisa_kit::{Look, font};
use kisa_text::whitespace::trim;
use rune::{El, LiveRegion, TextEdit, Tx, col, el, row, text};

pub(super) struct Learn {
    /// What the new style is like. `None` rewrites the generic ones.
    description: Option<TextEdit>,
    /// Accounts that are not to be learned from. The others are, also one that comes meanwhile.
    left_out: Vec<AccountId>,
    /// This dialog waits for what is being learned.
    is_waiting: bool,
    error: Option<String>,
}

pub(super) fn open(ui: &mut Ui, is_new: bool) {
    let learn = Learn {
        description: is_new.then(|| TextEdit::new("")),
        left_out: Vec::new(),
        is_waiting: false,
        error: None,
    };
    styles(ui).open = Some(Open::Learn(Box::new(learn)));
}

fn learn(ui: &mut Ui) -> Option<&mut Learn> {
    match &mut styles(ui).open {
        Some(Open::Learn(learn)) => Some(learn),
        _ => None,
    }
}

/// What the dialog waits for goes on without it.
fn close(ui: &mut Ui, _: &mut Tx) {
    styles(ui).open = None;
}

fn stop(ui: &mut Ui, tx: &mut Tx) {
    shell::stop_learning(ui, tx);
    close(ui, tx);
}

fn sources<'a>(ui: &'a Ui, learn: &Learn) -> Vec<&'a SentMailCount> {
    ui.data
        .writing_styles
        .senders()
        .filter(|it| !learn.left_out.contains(&it.account_id))
        .collect()
}

fn can_start(ui: &Ui, learn: &Learn) -> bool {
    let is_described = learn
        .description
        .as_ref()
        .is_none_or(|it| !trim(&it.text).is_empty());
    is_described
        && !sources(ui, learn).is_empty()
        && !ui.data.writing_styles.is_learning()
        && data::reader(&ui.data.ai).is_some()
}

pub(in crate::settings) fn start(ui: &mut Ui, tx: &mut Tx) {
    let Some(Open::Learn(open)) = &ui.main().settings.view.styles.open else {
        return;
    };
    if !can_start(ui, open) {
        return;
    }
    let accounts = sources(ui, open)
        .into_iter()
        .map(|it| it.account_id.clone())
        .collect();
    let lesson = match &open.description {
        Some(description) => StyleLesson::Described(trim(&description.text).to_owned()),
        None => StyleLesson::Generic,
    };
    let is_started = shell::learn_styles(ui, accounts, lesson, tx);
    if let Some(learn) = learn(ui) {
        learn.is_waiting = is_started;
        learn.error = None;
    }
}

/// What was learned, if this dialog still waits for it. Gives back what is left to tell the user.
pub(crate) fn learned_in_dialog(
    ui: &mut Ui,
    reply: Reply<Vec<WritingStyle>>,
) -> Option<Reply<Vec<WritingStyle>>> {
    let Some(learn) = learn(ui).filter(|learn| learn.is_waiting) else {
        return Some(reply);
    };
    learn.is_waiting = false;
    let is_new = learn.description.is_some();
    let learned = match reply {
        Err(error) => {
            learn.error = Some(error.message().to_owned());
            return None;
        }
        Ok(learned) => learned,
    };
    styles(ui).open = None;
    // To look over what AI made of the emails, and which it took.
    if let Some(style) = learned.first().filter(|_| is_new) {
        editor::open(ui, style, true);
        return None;
    }
    Some(Ok(learned))
}

pub(super) fn dialog(ui: &Ui, look: Look, learn: &Learn, layer: &mut Vec<El>) {
    let is_new = learn.description.is_some();
    let reader = data::reader(&ui.data.ai).unwrap_or("AI");
    let title = if is_new {
        "New writing style"
    } else {
        "Learn how you write"
    };
    let purpose = if is_new {
        "Describe a way you write. AI finds emails you sent like that and learns the style from them."
    } else {
        "AI rewrites the styles you have not changed, each from emails you sent that fit it."
    };
    let mut dialog = Dialog::new("learn-style", title)
        .description(purpose)
        .width(480.0);
    if let Some(description) = &learn.description {
        dialog = dialog.child(description_field(look, description, learn.is_waiting));
    }
    dialog = match accounts(ui, look, learn) {
        Some(accounts) => dialog.child(accounts),
        None => dialog,
    };
    let note = if learn.is_waiting {
        "This can take a few minutes. You can close this window: Kisa goes on, and says when it is done."
            .to_owned()
    } else {
        format!(
            "{reader} reads up to {MAX_STYLE_EMAILS} recent emails you sent, with their subjects and \
             recipients. Quoted replies, links, addresses and long numbers are taken out of the text \
             first, and emails that seem to mix in words of others are left out. A few short passages are kept in Kisa as examples and go along when AI writes \
             for you."
        )
    };
    dialog = dialog.child(dialog_description(look, note));
    if let Some(error) = &learn.error {
        dialog = dialog.child(field_error(look, error.clone()));
    } else if ui.data.writing_styles.senders().next().is_none() {
        dialog = dialog.child(field_error(
            look,
            "There are no sent emails to learn from yet",
        ));
    }
    let own = (is_new && !learn.is_waiting).then(|| {
        Button::new("learn-style-own")
            .label("Write it myself")
            .variant(Variant::Ghost)
            .on_press(|ui: &mut Ui, _: &mut Tx| editor::open_blank(ui))
            .build(look)
    });
    let go = if learn.is_waiting {
        working(look)
    } else {
        Button::new("learn-style-go")
            .label(if is_new { "Create" } else { "Learn" })
            .icon(&SPARKLES)
            .disabled(!can_start(ui, learn))
            .on_press(start)
            .build(look)
            .min_w(64.0)
    };
    let stop = Button::new("learn-style-cancel")
        .label(if learn.is_waiting { "Stop" } else { "Cancel" })
        .variant(Variant::Secondary)
        .on_press(if learn.is_waiting { stop } else { close })
        .build(look)
        .min_w(64.0);
    dialog
        .child(
            row()
                .items_center()
                .gap(8.0)
                .directional_focus()
                .children(own)
                .child(el().grow(1.0))
                .child(stop)
                .child(go),
        )
        .build(look, true, close, layer);
}

fn working(look: Look) -> El {
    let ink = look.theme.foreground;
    row()
        .role("status")
        .live_region(LiveRegion::Polite)
        .items_center()
        .gap(6.0)
        .h(28.0)
        .px(8.0)
        .child(spinner(look, 12.0).color(ink))
        .child(
            text("Reading your emails…")
                .font(font::medium(font::XS_RELAXED))
                .color(ink),
        )
}

fn description_field(look: Look, description: &TextEdit, is_disabled: bool) -> El {
    let input = Input::new("learn-style-description", description)
        .name("What the style is like")
        .spellcheck()
        .placeholder("Friendly professional, or how I write to clients")
        .autofocus()
        .on_submit(start)
        .with(|field| {
            field.on_edit_opt(|ui: &mut Ui| learn(ui).and_then(|it| it.description.as_mut()))
        });
    let look_of_field = FieldLook {
        max: MAX_STYLE_DESCRIPTION_LENGTH,
        disabled: is_disabled,
        ..FieldLook::default()
    };
    Field::new(field(look, input, look_of_field))
        .label("What is it like?")
        .build(look)
}

/// `None` with one account, where there is nothing to choose.
fn accounts(ui: &Ui, look: Look, learn: &Learn) -> Option<El> {
    let accounts = ui.data.accounts.ids();
    if accounts.len() < 2 {
        return None;
    }
    let rows = accounts.into_iter().map(|account_id| {
        let count = ui.data.writing_styles.sent_by(&account_id);
        let is_chosen = count > 0 && !learn.left_out.contains(&account_id);
        let is_disabled = count == 0 || learn.is_waiting;
        let address = account_id.as_str().to_owned();
        let sent = match count {
            0 => "No sent emails".to_owned(),
            1 => "1 sent email".to_owned(),
            MAX_STYLE_EMAILS.. => format!("{MAX_STYLE_EMAILS} or more sent emails"),
            _ => format!("{count} sent emails"),
        };
        let toggle = move |ui: &mut Ui| toggle(ui, &account_id);
        let press = toggle.clone();
        let line = row()
            .items_center()
            .gap(8.0)
            .child(
                Checkbox::new(
                    format!("learn-from-{address}"),
                    format!("Learn from {address}, {sent}"),
                    is_chosen,
                )
                .disabled(is_disabled)
                .on_toggle(move |ui: &mut Ui, _| toggle(ui))
                .build(look),
            )
            .child(
                text(address)
                    .font(font::XS)
                    .color(look.theme.foreground)
                    .truncate()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .a11y_hidden(),
            )
            .child(
                text(sent)
                    .font(font::XS)
                    .color(look.theme.muted_foreground)
                    .nowrap()
                    .a11y_hidden(),
            );
        if is_disabled {
            line
        } else {
            line.on_press(move |ui: &mut Ui| press(ui))
        }
    });
    Some(
        col()
            .items_stretch()
            .gap(8.0)
            .role("group")
            .label("Learn from")
            .child(field_label(look, "Learn from").a11y_hidden())
            .children(rows),
    )
}

fn toggle(ui: &mut Ui, account_id: &AccountId) {
    let Some(learn) = learn(ui) else {
        return;
    };
    match learn.left_out.iter().position(|it| it == account_id) {
        Some(at) => {
            learn.left_out.remove(at);
        }
        None => learn.left_out.push(account_id.clone()),
    }
}

/// Describes a style and lets AI learn it, as the user would.
#[cfg(feature = "scenes")]
pub(super) fn describe(ui: &mut Ui, description: &str, tx: &mut Tx) {
    if let Some(learn) = learn(ui) {
        learn.description = Some(TextEdit::new(description));
    }
    start(ui, tx);
}

#[cfg(test)]
pub(in crate::settings) fn open_and_leave_out(ui: &mut Ui, account_id: &AccountId) {
    open(ui, false);
    toggle(ui, account_id);
}
