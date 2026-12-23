//! The links, addresses and other lines of a card, in the order they appear.

use super::super::super::rows::{BUTTON_SIDE, FieldLook, field};
use super::controls::{caption, section, wired};
use super::draft::Item;
use super::{Editor, edit, editor};
use crate::ui::Ui;
use kisa_contracts::{
    Account, MAX_SIGNATURE_ITEM_LABEL_LENGTH, MAX_SIGNATURE_ITEM_VALUE_LENGTH, MAX_SIGNATURE_ITEMS,
    SignatureItemKind,
};
use kisa_kit::Look;
use kisa_kit::icons::lucide::{GRIP_VERTICAL, PLUS, TRASH_2};
use kisa_kit::icons::stroke;
use kisa_kit::paint::radius;
use kisa_kit::ui::button::{Button, Size, Variant};
use kisa_kit::ui::input::Input;
use kisa_kit::ui::menu::{Menu, MenuItem, MenuWidth};
use kisa_kit::ui::select::Select;
use kisa_kit::ui::sortable::SortableList;
use rune::{Align, Cursor, El, TextEdit, Tx, el, row};
use uuid::Uuid;

const KINDS: [(SignatureItemKind, &str); 4] = [
    (SignatureItemKind::Link, "Link"),
    (SignatureItemKind::Email, "Email"),
    (SignatureItemKind::Phone, "Phone"),
    (SignatureItemKind::Text, "Text"),
];

/// Label, title in the menu, placeholder of the address.
const PRESETS: [(&str, &str, &str); 4] = [
    ("GitHub", "GitHub", "https://github.com/"),
    ("LinkedIn", "LinkedIn", "https://linkedin.com/in/"),
    ("X", "X", "https://x.com/"),
    ("Book a call", "Booking link", "https://cal.com/"),
];

fn kind_name(kind: SignatureItemKind) -> &'static str {
    KINDS
        .into_iter()
        .find(|(other, _)| *other == kind)
        .map_or("", |(_, name)| name)
}

fn placeholder(item: &Item) -> &'static str {
    match item.kind {
        SignatureItemKind::Link => PRESETS
            .into_iter()
            .find(|(label, ..)| *label == item.label.text)
            .map_or("https://example.com", |(.., placeholder)| placeholder),
        SignatureItemKind::Email => "you@example.com",
        SignatureItemKind::Phone => "+1 555 0100",
        SignatureItemKind::Text => "San Francisco · PT",
    }
}

fn add(ui: &mut Ui, kind: SignatureItemKind, label: &str, value: &str) {
    edit(ui, |draft| {
        if draft.items.len() < MAX_SIGNATURE_ITEMS {
            draft.items.push(Item {
                id: Uuid::new_v4().to_string(),
                kind,
                label: TextEdit::new(label),
                value: TextEdit::new(value),
            });
        }
    });
}

fn change(ui: &mut Ui, id: &str, change: impl FnOnce(&mut Item)) {
    edit(ui, |draft| {
        if let Some(item) = draft.items.iter_mut().find(|item| item.id == id) {
            change(item);
        }
    });
}

fn add_menu(look: Look, editor: &Editor, account: &Account, layer: &mut Vec<El>) -> El {
    let is_full = editor.draft.items.len() >= MAX_SIGNATURE_ITEMS;
    let address = account.email().to_owned();
    let item = |id: &str, title: &str, kind, label: &'static str, value: String| {
        MenuItem::new(id, title)
            .on_select(move |ui: &mut Ui, _: &mut Tx| add(ui, kind, label, &value))
    };
    let mut menu = Menu::new("signature-add")
        .align(Align::End)
        .width(MenuWidth::Points(176.0))
        .item(item(
            "website",
            "Website link",
            SignatureItemKind::Link,
            "Website",
            String::new(),
        ))
        .item(item(
            "email",
            "Email address",
            SignatureItemKind::Email,
            "",
            address,
        ))
        .item(item(
            "phone",
            "Phone number",
            SignatureItemKind::Phone,
            "",
            String::new(),
        ))
        .item(item(
            "text",
            "Plain text",
            SignatureItemKind::Text,
            "",
            String::new(),
        ))
        .separator();
    for (label, title, _) in PRESETS {
        menu = menu.item(item(
            label,
            title,
            SignatureItemKind::Link,
            label,
            String::new(),
        ));
    }
    menu.build(
        look,
        Button::new("signature-add")
            .label("Add item")
            .icon(&PLUS)
            .px(BUTTON_SIDE)
            .size(Size::Sm)
            .variant(Variant::Secondary)
            .disabled(editor.is_saving || is_full),
        &editor.add_menu,
        |ui: &mut Ui| &mut self::editor(ui).add_menu,
        layer,
    )
}

pub(super) fn form(look: Look, editor: &Editor, account: &Account, layer: &mut Vec<El>) -> El {
    let menu = add_menu(look, editor, account, layer);
    let items = &editor.draft.items;
    let content = if items.is_empty() {
        caption(
            look,
            "Add a website, your email, a phone number or social links. They appear in this order, \
             separated by dots.",
        )
        .wrap()
    } else {
        let mut list = SortableList::new("signature-items", "Signature info and links").gap(6.0);
        for (at, item) in items.iter().enumerate() {
            let name = [&item.label.text, &item.value.text]
                .into_iter()
                .map(|text| text.trim())
                .find(|text| !text.is_empty())
                .map_or_else(
                    || format!("{} {}", kind_name(item.kind), at + 1),
                    ToOwned::to_owned,
                );
            let controls = controls(look, editor, (at, item), &name, layer);
            let grip = grip(look, &name, &item.id);
            list = list.row(item.id.clone(), name, move |handle| {
                let shown = row()
                    .items_center()
                    .gap(6.0)
                    .child(handle.wire(grip))
                    .children(controls);
                if handle.is_moving() {
                    shown.opacity(0.6)
                } else {
                    shown
                }
            });
        }
        list.build(
            look,
            &editor.order,
            |ui: &mut Ui| &mut self::editor(ui).order,
            |ui: &mut Ui, order: Vec<String>, _: &mut Tx| {
                edit(ui, |draft| {
                    draft
                        .items
                        .sort_by_key(|item| order.iter().position(|id| *id == item.id));
                });
            },
        )
    };
    section(look, "Info & links", Some(menu), vec![content])
}

fn grip(look: Look, name: &str, id: &str) -> El {
    let theme = look.theme;
    let face = row()
        .key(format!("signature-item-grip-{id}"))
        .w(24.0)
        .h(24.0)
        .center()
        .radius(radius::SM)
        .focus_ring(2.0, 0.0, theme.ring)
        .cursor(Cursor::Grab)
        .hover_group()
        .child(
            stroke(&GRIP_VERTICAL, 14.0, 2.0)
                .color(theme.muted_foreground)
                .group_color(theme.foreground),
        );
    rune_headless::Button::new(face)
        .label(format!("Reorder {name}"))
        .build()
}

/// The controls of one line, after its handle.
fn controls(
    look: Look,
    editor: &Editor,
    (at, item): (usize, &Item),
    name: &str,
    layer: &mut Vec<El>,
) -> Vec<El> {
    let disabled = editor.is_saving;
    let number = at + 1;
    let of = item.id.clone();
    let mut kinds = Select::new(format!("signature-kind-{at}"), format!("Type for {name}"))
        .current(Some(kind_name(item.kind)))
        .width(80.0)
        .disabled(disabled);
    for (_, kind) in KINDS {
        kinds = kinds.option(kind, kind);
    }
    let kinds = kinds.build(
        look,
        &editor.kinds[at],
        move |ui: &mut Ui| &mut self::editor(ui).kinds[at],
        move |ui: &mut Ui, chosen: &str, _: &mut Tx| {
            if let Some((kind, _)) = KINDS.into_iter().find(|(_, name)| *name == chosen) {
                change(ui, &of, |item| item.kind = kind);
            }
        },
        layer,
    );

    let is_link = item.kind == SignatureItemKind::Link;
    let of = item.id.clone();
    let label = is_link.then(|| {
        let input = Input::new(format!("signature-item-label-{}", item.id), &item.label)
            .name(format!("Label for link {number}"))
            .placeholder("Label")
            .spellcheck();
        let input = wired(input, move |draft| {
            let item = draft.items.iter_mut().find(|item| item.id == of)?;
            Some(&mut item.label)
        });
        el().w(96.0).child(field(
            look,
            input,
            FieldLook {
                max: MAX_SIGNATURE_ITEM_LABEL_LENGTH,
                disabled,
                ..FieldLook::default()
            },
        ))
    });
    let of = item.id.clone();
    let value = Input::new(format!("signature-item-value-{}", item.id), &item.value)
        .name(if is_link {
            format!("URL for link {number}")
        } else {
            format!("{} {number}", kind_name(item.kind))
        })
        .placeholder(placeholder(item));
    let value = wired(value, move |draft| {
        let item = draft.items.iter_mut().find(|item| item.id == of)?;
        Some(&mut item.value)
    });
    let value = field(
        look,
        value,
        FieldLook {
            max: MAX_SIGNATURE_ITEM_VALUE_LENGTH,
            invalid: item.is_invalid(),
            disabled,
            area: None,
        },
    );
    let of = item.id.clone();
    let remove = Button::icon_only(
        format!("signature-item-remove-{}", item.id),
        format!("Remove {name}"),
        &TRASH_2,
    )
    .disabled(disabled)
    .on_press(move |ui: &mut Ui, _: &mut Tx| {
        edit(ui, |draft| draft.items.retain(|item| item.id != of));
    })
    .build(look)
    .help("Remove item");

    std::iter::once(kinds)
        .chain(label)
        .chain([
            el().grow(1.0).flex_basis(0.0).min_w(0.0).child(value),
            remove,
        ])
        .collect()
}
