//! The signature as free text, with the toolbar of the message editor.

use super::draft::Draft;
use super::{Editor, edit, editor};
use crate::ui::Ui;
use kisa_composer::{Command, EditorColors, EditorOptions, ToolbarState, composer_editor};
use kisa_contracts::{MAX_SIGNATURE_HTML_LENGTH, MAX_SIGNATURE_TEXT_LENGTH, utf16_len};
use kisa_kit::icons::lucide::{
    BOLD, CODE, FILE_CODE, ITALIC, LINK, LIST, LIST_ORDERED, MINUS, QUOTE, REDO_2, STRIKETHROUGH,
    UNDERLINE, UNDO_2,
};
use kisa_kit::paint::radius;
use kisa_kit::ui::button::{Button, Variant};
use kisa_kit::ui::field_menu::field_menu;
use kisa_kit::ui::input::Input;
use kisa_kit::ui::input_group::{InputGroup, group_button};
use kisa_kit::ui::popover::Popover;
use kisa_kit::ui::toggle::Toggle;
use kisa_kit::ui::toolbar::{toolbar, toolbar_separator};
use kisa_kit::{Look, font};
use rune::{Align, El, Icon, ScrollSpec, Side, TextEdit, Tx, col, el, row, text};

const EDITOR: &str = "signature-freeform";

/// The popover for the address of a link.
pub(super) struct LinkEditor {
    is_open: bool,
    address: TextEdit,
    error: Option<&'static str>,
}

impl Default for LinkEditor {
    fn default() -> Self {
        Self {
            is_open: false,
            address: TextEdit::new(""),
            error: None,
        }
    }
}

/// Takes over what the text has become.
pub(super) fn changed(ui: &mut Ui) {
    edit(ui, |draft| {
        let value = draft.doc.value();
        draft.html = value.html;
        draft.text = value.text;
    });
}

fn run(ui: &mut Ui, command: Command, tx: &mut Tx) {
    if editor(ui).is_saving {
        return;
    }
    editor(ui).draft.doc.run(command);
    changed(ui);
    tx.focus(EDITOR, false);
}

pub(super) fn form(ui: &Ui, look: Look, layer: &mut Vec<El>) -> El {
    let theme = look.theme;
    let editor = &ui.main().settings.view.account.signature;
    let draft = &editor.draft;
    let options = EditorOptions {
        placeholder: "Best,\nYour name".to_owned(),
        label: "Email signature".to_owned(),
        enabled: !editor.is_saving,
        ..EditorOptions::new(EditorColors {
            text: theme.foreground,
            muted: theme.muted,
            muted_text: theme.muted_foreground,
            border: theme.border,
            primary: theme.primary,
            selection: look.selection,
        })
    };
    let field = composer_editor(
        EDITOR,
        &draft.doc,
        &options,
        |ui: &mut Ui| &mut self::editor(ui).draft.doc,
        |ui: &mut Ui, _: &mut Tx| changed(ui),
    );
    let field = field_menu(field, Some(draft.doc.edit()));
    let card = col()
        .items_stretch()
        .grow(1.0)
        .min_h(192.0)
        .radius(radius::LG)
        .clip_rounded(radius::LG)
        .fill(theme.card)
        .border(1.0, theme.border)
        .child(
            col()
                .items_stretch()
                .key("signature-freeform-scroll")
                .scroll(ScrollSpec::default())
                .grow(1.0)
                .flex_basis(0.0)
                .min_h(0.0)
                .child(el().px(17.0).pt(9.0).pb(8.0).child(field)),
        )
        .child(el().h(1.0).fill(theme.background).inert())
        .child(tools(look, editor, layer));
    let card = if editor.is_saving {
        card.opacity(0.5)
    } else {
        card
    };
    let form = col()
        .items_stretch()
        .gap(8.0)
        .grow(1.0)
        .min_h(0.0)
        .px(20.0)
        .pt(16.0)
        .pb(20.0)
        .child(card)
        .child(length(ui, look, draft));
    // Its padding must not count when the two panes share the width.
    col().items_stretch().child(form)
}

/// How much of what is allowed the text takes.
fn length(ui: &Ui, look: Look, draft: &Draft) -> El {
    let theme = look.theme;
    let typed = utf16_len(&draft.text);
    let number = |value: usize| ui.clock.locale().number(value as u64);
    let warning = (utf16_len(&draft.html) > MAX_SIGNATURE_HTML_LENGTH)
        .then(|| text("Reduce the formatting to save.").color(theme.destructive));
    row()
        .items_center()
        .justify_between()
        .gap(12.0)
        .role("status")
        .child(row().children(warning.map(|warning| warning.font(font::XS))))
        .child(
            text(format!(
                "{}/{}",
                number(typed),
                number(MAX_SIGNATURE_TEXT_LENGTH)
            ))
            .font(font::tabular(font::XS))
            .color(if typed > MAX_SIGNATURE_TEXT_LENGTH {
                theme.destructive
            } else {
                theme.muted_foreground
            }),
        )
}

// ---------------------------------------------------------------- Toolbar

/// In a pane this narrow the buttons are smaller than in a composer.
fn narrow(button: El) -> El {
    button.w(24.0).h(24.0)
}

fn tools(look: Look, editor: &Editor, layer: &mut Vec<El>) -> El {
    let shows = editor.draft.doc.toolbar();
    let disabled = editor.is_saving;
    let toggle = |name: &'static str, art: &'static Icon, command: Command| {
        let toggle = Toggle::new(
            format!("signature-tool-{name}"),
            name,
            shows.is_active(command),
        )
        .icon(art)
        .disabled(disabled)
        .on_toggle(move |ui: &mut Ui, tx: &mut Tx| run(ui, command, tx));
        narrow(toggle.build(look)).help(name)
    };
    let button = |name: &'static str, art: &'static Icon, command: Command, is_possible: bool| {
        let button = Button::icon_only(format!("signature-tool-{name}"), name, art)
            .disabled(disabled || !is_possible)
            .on_press(move |ui: &mut Ui, tx: &mut Tx| run(ui, command, tx));
        narrow(button.build(look)).help(name)
    };
    let link = link(look, editor, shows, layer);
    row().px(8.0).py(4.0).child(
        toolbar(
            "Formatting",
            [
                toggle("Bold", &BOLD, Command::Bold),
                toggle("Italic", &ITALIC, Command::Italic),
                toggle("Underline", &UNDERLINE, Command::Underline),
                toggle("Strikethrough", &STRIKETHROUGH, Command::Strike),
                toggle("Inline code", &CODE, Command::Code),
                link,
                toolbar_separator(look),
                toggle("Bulleted list", &LIST, Command::BulletList),
                toggle("Numbered list", &LIST_ORDERED, Command::NumberedList),
                toggle("Quote", &QUOTE, Command::Quote),
                toggle("Code block", &FILE_CODE, Command::CodeBlock),
                button("Horizontal rule", &MINUS, Command::Rule, true),
                toolbar_separator(look),
                button("Undo", &UNDO_2, Command::Undo, shows.can_undo),
                button("Redo", &REDO_2, Command::Redo, shows.can_redo),
            ],
        )
        .flex_wrap()
        .gap(0.0),
    )
}

// ---------------------------------------------------------------- Links

fn apply(ui: &mut Ui, tx: &mut Tx) {
    let editor = editor(ui);
    let typed = editor.link.address.text.clone();
    if let Err(error) = editor.draft.doc.set_link(&typed) {
        editor.link.error = Some(error.message());
        return;
    }
    editor.link.is_open = false;
    changed(ui);
    tx.focus(EDITOR, false);
}

fn remove(ui: &mut Ui, tx: &mut Tx) {
    let editor = editor(ui);
    editor.draft.doc.remove_link();
    editor.link.is_open = false;
    changed(ui);
    tx.focus(EDITOR, false);
}

fn link(look: Look, editor: &Editor, shows: ToolbarState, layer: &mut Vec<El>) -> El {
    let link = &editor.link;
    // Something that opens a popover cannot be pressed as well, so the name says that the caret is
    // in a link, and the fill shows it.
    let name = if shows.link { "Edit link" } else { "Link" };
    let trigger = Button::icon_only("signature-link", name, &LINK)
        .variant(if shows.link {
            Variant::Secondary
        } else {
            Variant::Ghost
        })
        .disabled(editor.is_saving);
    let input = Input::new("signature-link-address", &link.address)
        .name("Link address")
        .placeholder("https://example.com")
        .autofocus()
        .on_edit(|ui: &mut Ui| &mut self::editor(ui).link.address)
        .on_change(|ui: &mut Ui, _: &mut Tx| self::editor(ui).link.error = None)
        .on_submit(apply);
    let mut group = InputGroup::new(input).invalid(link.error.is_some());
    if shows.link {
        group = group.end_tight(
            group_button(Button::new("signature-link-remove").label("Remove"))
                .on_press(remove)
                .build(look),
        );
    }
    let group = group.end_tight(
        group_button(Button::new("signature-link-apply").label("Apply"))
            .variant(Variant::Secondary)
            .on_press(apply)
            .build(look),
    );
    let mut content = col()
        .items_stretch()
        .gap(6.0)
        .key("signature-link-content")
        .on_mount(|ui: &mut Ui, _: &mut Tx| {
            let editor = self::editor(ui);
            let address = editor.draft.doc.link_href().unwrap_or_default().to_owned();
            kisa_kit::ui::input::put_text(&mut editor.link.address, address);
            editor.link.error = None;
        })
        .child(group.build(look));
    if let Some(error) = link.error {
        content = content.child(
            text(error)
                .font(font::XS_RELAXED)
                .color(look.theme.destructive)
                .px(4.0)
                .role("alert"),
        );
    }
    let trigger = Popover::new("signature-link", name)
        .side(Side::Top)
        .align(Align::Start)
        .width(Some(320.0))
        .padding(8.0)
        .child(content)
        .build(
            look,
            trigger,
            link.is_open,
            |ui: &mut Ui| &mut self::editor(ui).link.is_open,
            layer,
        );
    narrow(trigger).help(name)
}
