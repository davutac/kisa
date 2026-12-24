//! The editor of an account's signature: a card of fields or free text, with a preview of what mail
//! will carry.
//!
//! What was entered lives as long as the dialog and goes only to the account it was opened for.

mod card;
mod controls;
mod draft;
mod freeform;
mod items;
mod picture;
mod preview;

use super::super::rows::{BUTTON_SIDE, build, quiet};
use super::super::target::Setting;
use super::super::{is_on_page, state};
use super::{titled, view};
use crate::data::account_settings;
use crate::ui::Ui;
use crate::windows::{MAIN, TITLEBAR_HEIGHT};
use draft::{Draft, Mode};
use kisa_contracts::{
    Account, AccountId, AccountSettings, AccountSettingsUpdate, EmailSignature,
    MAX_SIGNATURE_HTML_LENGTH, MAX_SIGNATURE_ITEMS, MAX_SIGNATURE_TEXT_LENGTH, utf16_len,
};
use kisa_kit::icons::lucide::COPY;
use kisa_kit::scroll_fade::{EdgeFades, FadeSize, scroll_fade_y};
use kisa_kit::ui::button::{Button, Variant};
use kisa_kit::ui::color_picker::ColorState;
use kisa_kit::ui::dialog::{Dialog, dialog_description, dialog_footer, dialog_title};
use kisa_kit::ui::field::field_error;
use kisa_kit::ui::menu::{Menu, MenuItem, MenuState, MenuWidth};
use kisa_kit::ui::scroll_area::{BarLook, ScrollBar, scroll_area};
use kisa_kit::ui::select::SelectState;
use kisa_kit::ui::sortable::SortableState;
use kisa_kit::ui::toast::{Toast, ToastKind};
use kisa_kit::{Look, font};
use kisa_shared::signature::{copy_signature_for_account, describe_signature, is_signature_empty};
use rune::{Align, El, ScrollSpec, Tx, col, el, row as line, text};

const EDIT: &str = "account-signature-edit";
const HIGHEST: f32 = 640.0;
const WIDEST: f32 = 960.0;
const PICKER_START: &str = "#3b82f6";

/// The dialog. It is there while it is closed too, empty, so that its fields always have a place.
pub(super) struct Editor {
    pub is_open: bool,
    /// Counts the openings, so that a late answer does not reach the next one.
    opening: u64,
    account_id: Option<AccountId>,
    draft: Draft,
    preview: preview::Preview,
    is_saving: bool,
    is_staging: bool,
    copy_menu: MenuState,
    add_menu: MenuState,
    kinds: [SelectState; MAX_SIGNATURE_ITEMS],
    order: SortableState,
    accent: ColorState,
    accent_open: bool,
    link: freeform::LinkEditor,
    form_scroll: Scroll,
    preview_scroll: Scroll,
}

#[derive(Default)]
struct Scroll {
    fades: EdgeFades,
    bar: ScrollBar,
}

impl Default for Editor {
    fn default() -> Self {
        Self {
            is_open: false,
            opening: 0,
            account_id: None,
            draft: Draft::default(),
            preview: preview::Preview::default(),
            is_saving: false,
            is_staging: false,
            copy_menu: MenuState::default(),
            add_menu: MenuState::default(),
            kinds: Default::default(),
            order: SortableState::default(),
            accent: ColorState::new(PICKER_START),
            accent_open: false,
            link: freeform::LinkEditor::default(),
            form_scroll: Scroll::default(),
            preview_scroll: Scroll::default(),
        }
    }
}

fn editor(ui: &mut Ui) -> &mut Editor {
    &mut view(ui).signature
}

/// Names one opening of the editor, for answers that come later.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Ticket {
    visit: u64,
    opening: u64,
}

fn ticket(ui: &mut Ui) -> Ticket {
    Ticket {
        visit: state(ui).visit,
        opening: editor(ui).opening,
    }
}

/// The editor, if it is still the one of this opening.
fn of_ticket(ui: &mut Ui, ticket: Ticket) -> Option<&mut Editor> {
    if !is_on_page(ui, ticket.visit) {
        return None;
    }
    Some(editor(ui)).filter(|editor| editor.is_open && editor.opening == ticket.opening)
}

/// Changes what was entered, and the preview with it.
fn edit(ui: &mut Ui, change: impl FnOnce(&mut Draft)) {
    let editor = editor(ui);
    if editor.is_saving {
        return;
    }
    change(&mut editor.draft);
    preview::refresh(ui);
}

/// Puts another signature into both forms.
fn replace(ui: &mut Ui, draft: Draft) {
    let editor = editor(ui);
    editor
        .accent
        .set(draft.accent.as_deref().unwrap_or(PICKER_START));
    editor.draft = draft;
    picture::load(ui);
    preview::refresh(ui);
}

fn open(ui: &mut Ui, account_id: AccountId, is_dark: bool) {
    let settings = ui.data.account_settings.of(&account_id);
    let opening = editor(ui).opening + 1;
    *editor(ui) = Editor {
        is_open: true,
        opening,
        account_id: Some(account_id),
        preview: preview::Preview::new(is_dark),
        ..Editor::default()
    };
    replace(ui, Draft::of(&settings.email_signature, None));
}

fn close(ui: &mut Ui) {
    if !editor(ui).is_saving {
        let opening = editor(ui).opening;
        *editor(ui) = Editor {
            opening,
            ..Editor::default()
        };
    }
}

/// Saves for the account the editor was opened for. A refusal leaves the editor open with all that
/// was entered.
fn save(ui: &mut Ui) {
    let editor = editor(ui);
    let Some(account_id) = editor.account_id.clone().filter(|_| !editor.is_saving) else {
        return;
    };
    let (signature, image) = editor.draft.signature();
    editor.is_saving = true;
    let ticket = ticket(ui);
    let update = AccountSettingsUpdate::Signature {
        account_id,
        signature,
        image,
    };
    ui.ask(
        MAIN,
        |service, done| service.update_account_settings(MAIN, update, done),
        move |ui, reply, tx| {
            if let Some(editor) = of_ticket(ui, ticket) {
                editor.is_saving = false;
            }
            match reply {
                Ok(settings) => {
                    account_settings::changed(ui, Ok(settings));
                    if of_ticket(ui, ticket).is_some() {
                        close(ui);
                    }
                    ui.toast(MAIN, Toast::new(ToastKind::Success, "Signature saved"), tx);
                }
                Err(error) => ui.show_error(MAIN, error.message(), tx),
            }
        },
    );
}

fn copy_from(ui: &mut Ui, source: &Account, tx: &mut Tx) {
    let Some(account_id) = editor(ui).account_id.clone() else {
        return;
    };
    let settings = ui.data.account_settings.of(&source.account_id);
    let copied = copy_signature_for_account(
        &settings.email_signature,
        source.email(),
        account_id.as_str(),
    );
    replace(ui, Draft::of(&copied, Some(&source.account_id)));
    let toast = Toast::new(
        ToastKind::Success,
        format!("Copied from {}", source.email()),
    );
    ui.toast(MAIN, toast, tx);
}

// ---------------------------------------------------------------- What it looks like

pub(super) fn row(ui: &Ui, look: Look, settings: &AccountSettings) -> El {
    let signature = &settings.email_signature;
    let description = if is_signature_empty(signature) {
        "Add an image, role, and links to outgoing mail from this account.".to_owned()
    } else {
        describe_signature(signature)
    };
    let account_id = settings.account_id.clone();
    let is_dark = look.theme.dark;
    let edit = Button::new(EDIT)
        .label("Edit")
        .name(format!("Edit email signature for {account_id}"))
        .variant(Variant::Secondary)
        .on_press(quiet(move |ui| open(ui, account_id.clone(), is_dark)));
    build(
        ui,
        look,
        Setting::Signature,
        titled(look, "Email signature", &description).action(edit.build(look)),
    )
}

pub(super) fn dialog(ui: &Ui, look: Look, account: &Account, layer: &mut Vec<El>) {
    let editor = &ui.main().settings.view.account.signature;
    if !editor.is_open {
        return;
    }
    let mut above = Vec::new();
    let about = format!(
        "Added to mail you send from {}. You can remove it from any draft.",
        account.email()
    );
    let form = match editor.draft.mode {
        Mode::Card => card::form(ui, look, account, &mut above),
        Mode::Freeform => freeform::form(ui, look, &mut above),
    };
    let (tabs, form) = controls::mode_tabs(look, editor.draft.mode, form);
    let preview = preview::pane(look, ui.prefs.zoom(), editor);
    let theme = look.theme;
    let line_across = || el().h(1.0).w_full().fill(theme.border).inert();
    let panes = if look.md {
        line()
            .items_stretch()
            .grow(1.0)
            .flex_basis(0.0)
            .min_h(0.0)
            .child(form.grow(1.15).flex_basis(0.0).min_w(0.0).min_h(0.0))
            .child(el().w(1.0).fill(theme.border).inert())
            .child(preview.grow(1.0).flex_basis(0.0).min_w(0.0).min_h(0.0))
    } else {
        // The preview first, and both in one scroll.
        col()
            .items_stretch()
            .key("signature-panes")
            .scroll(ScrollSpec::default())
            .grow(1.0)
            .flex_basis(0.0)
            .min_h(0.0)
            .child(preview)
            .child(line_across())
            .child(form)
    };
    let (_, height) = look.window;
    let mut dialog = Dialog::new("signature", "Email signature")
        .description(about.clone())
        .hide_title()
        .width(WIDEST)
        .height(HIGHEST.min(height - 2.0 * (TITLEBAR_HEIGHT + 12.0)))
        .padding(0.0)
        .gap(0.0)
        .closable(!editor.is_saving)
        .child(header(ui, look, account, &about, tabs, &mut above))
        .child(line_across())
        .child(panes)
        .child(line_across())
        .child(footer(ui, look, account));
    if editor.is_saving {
        dialog = dialog.without_close_button();
    }
    dialog.build(look, true, |ui: &mut Ui, _: &mut Tx| close(ui), layer);
    layer.append(&mut above);
}

fn header(
    ui: &Ui,
    look: Look,
    account: &Account,
    about: &str,
    tabs: El,
    layer: &mut Vec<El>,
) -> El {
    let title = col()
        .items_stretch()
        .gap(4.0)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .child(dialog_title(look, "Email signature"))
        .child(dialog_description(look, about.to_owned()));
    line()
        .items_start()
        .gap(16.0)
        .pl(20.0)
        .pr(44.0)
        .py(16.0)
        .child(title)
        .child(
            line()
                .items_center()
                .gap(8.0)
                .child(tabs)
                .children(copy_menu(ui, look, account, layer)),
        )
}

/// The other accounts that have a signature.
fn copy_menu(ui: &Ui, look: Look, account: &Account, layer: &mut Vec<El>) -> Option<El> {
    let editor = &ui.main().settings.view.account.signature;
    let sources: Vec<&Account> = ui
        .data
        .accounts
        .all()
        .iter()
        .filter(|other| {
            let settings = ui.data.account_settings.of(&other.account_id);
            other.account_id != account.account_id && !is_signature_empty(&settings.email_signature)
        })
        .collect();
    if sources.is_empty() {
        return None;
    }
    let mut menu = Menu::new("signature-copy")
        .align(Align::End)
        .width(MenuWidth::Points(240.0));
    for source in sources {
        let copied = source.clone();
        let title = source.display_name.as_deref().unwrap_or(source.email());
        let mut item = MenuItem::new(source.email(), title)
            .on_select(move |ui: &mut Ui, tx: &mut Tx| copy_from(ui, &copied, tx));
        if source.display_name.is_some() {
            item = item.end(
                text(source.email().to_owned())
                    .font(font::px(11.0, 16.5))
                    .color(look.theme.muted_foreground)
                    .truncate()
                    .shrink()
                    .min_w(0.0),
            );
        }
        menu = menu.item(item);
    }
    Some(
        menu.build(
            look,
            Button::new("signature-copy")
                .label("Copy from…")
                .variant(Variant::Secondary)
                .icon(&COPY)
                .px(BUTTON_SIDE)
                .disabled(editor.is_saving),
            &editor.copy_menu,
            |ui: &mut Ui| &mut self::editor(ui).copy_menu,
            layer,
        ),
    )
}

fn can_save(editor: &Editor, stored: &EmailSignature) -> bool {
    let draft = &editor.draft;
    let is_too_long = draft.mode == Mode::Freeform
        && (utf16_len(&draft.text) > MAX_SIGNATURE_TEXT_LENGTH
            || utf16_len(&draft.html) > MAX_SIGNATURE_HTML_LENGTH);
    !(editor.is_saving
        || editor.is_staging
        || is_too_long
        || draft.has_bad_link()
        || draft.is_same(stored))
}

fn footer(ui: &Ui, look: Look, account: &Account) -> El {
    let editor = &ui.main().settings.view.account.signature;
    let settings = ui.data.account_settings.of(&account.account_id);
    let mut start = line().items_center().gap(12.0).grow(1.0).min_w(0.0);
    if !editor.preview.is_empty {
        start = start.child(
            Button::new("signature-clear")
                .label("Clear")
                .variant(Variant::Ghost)
                .disabled(editor.is_saving)
                .on_press(quiet(|ui| replace(ui, Draft::default())))
                .build(look),
        );
    }
    if editor.draft.has_bad_link() {
        start = start.child(field_error(
            look,
            "Links need a valid http:// or https:// address.",
        ));
    }
    let buttons = dialog_footer([
        Button::new("signature-cancel")
            .label("Cancel")
            .variant(Variant::Secondary)
            .disabled(editor.is_saving)
            .on_press(quiet(close))
            .build(look),
        Button::new("signature-save")
            .label(if editor.is_saving {
                "Saving…"
            } else {
                "Save"
            })
            .disabled(!can_save(editor, &settings.email_signature))
            .on_press(quiet(save))
            .build(look),
    ]);
    line()
        .items_center()
        .gap(8.0)
        .px(20.0)
        .py(12.0)
        .child(start)
        .child(buttons)
}

/// Lets a pane scroll by itself where the two stand side by side.
fn scrolling(
    look: Look,
    key: &str,
    scroll: &Scroll,
    fade: FadeSize,
    lens: impl Fn(&mut Editor) -> &mut Scroll + 'static,
    content: El,
) -> El {
    if !look.md {
        return content;
    }
    let list = scroll_fade_y(
        look,
        content.key(key.to_owned()).scroll(ScrollSpec::default()),
        scroll.fades,
        [fade; 2],
        move |ui: &mut Ui| &mut lens(editor(ui)).fades,
    );
    scroll_area(look, key, &scroll.bar, BarLook::Plain, list)
}

/// Opens the editor of the account on screen in one of its forms.
#[cfg(feature = "scenes")]
pub(in crate::settings) fn show(ui: &mut Ui, is_freeform: bool) {
    if let Some(account_id) = super::shown(ui) {
        open(ui, account_id, true);
        if is_freeform {
            edit(ui, |draft| draft.mode = Mode::Freeform);
        }
    }
}

#[cfg(test)]
pub(in crate::settings) mod testing {
    use super::*;

    pub fn open(ui: &mut Ui, account_id: &AccountId) {
        super::open(ui, account_id.clone(), false);
    }

    pub fn save(ui: &mut Ui) {
        super::save(ui);
    }

    /// Types a name into the card.
    pub fn type_name(ui: &mut Ui, name: &str) {
        edit(ui, |draft| draft.name = rune::TextEdit::new(name));
    }

    pub fn typed_name(ui: &mut Ui) -> String {
        editor(ui).draft.name.text.clone()
    }

    pub fn show_freeform(ui: &mut Ui, is_freeform: bool) {
        edit(ui, |draft| {
            draft.mode = if is_freeform {
                Mode::Freeform
            } else {
                Mode::Card
            };
        });
    }

    pub fn type_freeform(ui: &mut Ui, html: &str) {
        editor(ui).draft.doc.replace_content(html);
        freeform::changed(ui);
    }

    pub fn typed_freeform(ui: &mut Ui) -> String {
        editor(ui).draft.html.clone()
    }

    pub fn is_open(ui: &mut Ui) -> bool {
        editor(ui).is_open
    }
}
