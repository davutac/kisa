//! The dialog that creates a label or edits one: its name and its colour.

use super::badge::Badge;
use super::{Dialog, Request};
use crate::data::labels::upsert;
use crate::ui::Ui;
use crate::windows::WindowId;
use kisa_contracts::{Label, LabelBackground, LabelUpdate, NewLabel, Reply};
use kisa_kit::icons::lucide::{CHEVRON_DOWN, SHUFFLE};
use kisa_kit::spinner::spinner;
use kisa_kit::ui::button::{Button, Variant};
use kisa_kit::ui::color_picker::{ColorState, color_panel, swatch};
use kisa_kit::ui::dialog::Dialog as Frame;
use kisa_kit::ui::field;
use kisa_kit::ui::input::Input;
use kisa_kit::ui::popover::Popover;
use kisa_kit::ui::toast::{Toast, ToastKind};
use kisa_kit::{Look, font};
use kisa_shared::label_color::{label_color, random_label_color, seeded_label_color};
use kisa_text::whitespace;
use rune::{Align, Cx, El, TextEdit, Tx, col, icon, row, text};

const NAME: &str = "label-name";
const PREVIEW: &str = "label-preview";

/// What the dialog's fields hold. It stays while the dialog is closed, so that its lenses always
/// have something to lead to.
pub(super) struct Form {
    name: TextEdit,
    /// Until a colour is chosen, a new label shows the one that sync would give it.
    chosen: Option<LabelBackground>,
    picker: ColorState,
    is_picking: bool,
    is_saving: bool,
    focus_return: Option<&'static str>,
    /// Counts the times it was opened, so that an answer finds only the dialog that asked.
    opened: u64,
}

impl Default for Form {
    fn default() -> Self {
        Self {
            name: TextEdit::new(""),
            chosen: None,
            picker: ColorState::new(""),
            is_picking: false,
            is_saving: false,
            focus_return: None,
            opened: 0,
        }
    }
}

impl Form {
    fn trimmed(&self) -> &str {
        whitespace::trim(&self.name.text)
    }

    /// What the label looks like now.
    fn color(&self, label: Option<&Label>) -> LabelBackground {
        let saved = label.and_then(saved_color);
        self.chosen
            .clone()
            .or(saved)
            .unwrap_or_else(|| seeded_label_color(self.trimmed()))
    }

    /// The colour to send with an edit: only one that was chosen and is another.
    fn new_color(&self, label: &Label) -> Option<LabelBackground> {
        self.chosen
            .clone()
            .filter(|chosen| saved_color(label).as_ref() != Some(chosen))
    }

    fn choose(&mut self, color: &str) {
        if let Ok(color) = LabelBackground::new(color.to_lowercase()) {
            self.chosen = Some(color);
        }
    }
}

fn saved_color(label: &Label) -> Option<LabelBackground> {
    LabelBackground::new(label.color.as_ref()?.background.clone()).ok()
}

/// What differs between creating and editing.
struct Words {
    title: &'static str,
    description: &'static str,
    submit: &'static str,
    saving: &'static str,
    success: &'static str,
}

const CREATE: Words = Words {
    title: "Create label",
    description: "Add a label for",
    submit: "Create label",
    saving: "Creating…",
    success: "Created",
};

const EDIT: Words = Words {
    title: "Edit label",
    description: "Update the label for",
    submit: "Save changes",
    saving: "Saving…",
    success: "Updated",
};

fn words(request: &Request) -> &'static Words {
    if request.label.is_some() {
        &EDIT
    } else {
        &CREATE
    }
}

/// `focus_return` is what has the keyboard afterwards, where that is not what has it now.
pub(super) fn open(
    ui: &mut Ui,
    win: WindowId,
    request: Request,
    focus_return: Option<&'static str>,
    _tx: &mut Tx,
) {
    let labels = &mut ui.window_mut(win).labels;
    let label = request.label.as_ref();
    let mut form = Form {
        name: TextEdit::new(label.map_or("", |label| &label.name)),
        focus_return,
        opened: labels.form.opened + 1,
        ..Form::default()
    };
    form.picker = ColorState::new(form.color(label).as_str());
    labels.form = form;
    labels.dialog = Some(Dialog { request });
}

/// Another label of the account has the name already.
fn is_taken(ui: &Ui, request: &Request, name: &str) -> bool {
    let own = request.label.as_ref().map(|label| &label.id);
    let labels = ui.data.labels.of(&request.account_id);
    labels
        .iter()
        .any(|label| Some(&label.id) != own && label.name == name)
}

fn can_save(ui: &Ui, form: &Form, request: &Request) -> bool {
    let name = form.trimmed();
    let has_changes = request
        .label
        .as_ref()
        .is_none_or(|label| label.name != name || form.new_color(label).is_some());
    !name.is_empty() && !form.is_saving && has_changes && !is_taken(ui, request, name)
}

// ---------------------------------------------------------------- Saving

fn save(ui: &mut Ui, win: WindowId) {
    let Some(labels) = ui.window(win).map(|window| &window.labels) else {
        return;
    };
    let Some(Dialog { request }) = &labels.dialog else {
        return;
    };
    let form = &labels.form;
    if !can_save(ui, form, request) {
        return;
    }
    let (account_id, name) = (request.account_id.clone(), form.trimmed().to_owned());
    let opened = form.opened;
    let then = {
        let account_id = account_id.clone();
        move |ui: &mut Ui, reply: Reply<Label>, tx: &mut Tx| {
            saved(ui, win, opened, &account_id, reply, tx);
        }
    };
    match &request.label {
        None => {
            let label = NewLabel {
                account_id,
                color: Some(form.color(None)),
                name,
            };
            ui.ask(win, |service, done| service.create_label(label, done), then);
        }
        Some(label) => {
            let update = LabelUpdate {
                account_id,
                color: form.new_color(label),
                label_id: label.id.clone(),
                name,
            };
            ui.ask(
                win,
                |service, done| service.update_label(update, done),
                then,
            );
        }
    }
    ui.window_mut(win).labels.form.is_saving = true;
}

fn saved(
    ui: &mut Ui,
    win: WindowId,
    opened: u64,
    account_id: &kisa_contracts::AccountId,
    reply: Reply<Label>,
    tx: &mut Tx,
) {
    let labels = &mut ui.window_mut(win).labels;
    let is_open = labels.form.opened == opened;
    if is_open {
        labels.form.is_saving = false;
    }
    let label = match reply {
        Ok(label) => label,
        Err(error) => {
            ui.show_error(win, error.message(), tx);
            return;
        }
    };
    let dialog = labels.dialog.take_if(|_| is_open);
    upsert(ui, account_id, label.clone());
    let Some(Dialog { request }) = dialog else {
        return;
    };
    let success = words(&request).success;
    if let Some(on_saved) = request.on_saved {
        on_saved(ui, &label, tx);
    }
    let message = format!("{success} “{}”", label.name);
    ui.toast(win, Toast::new(ToastKind::Success, message), tx);
}

fn close(ui: &mut Ui, win: WindowId) {
    let labels = &mut ui.window_mut(win).labels;
    if !labels.form.is_saving {
        labels.dialog = None;
    }
}

// ---------------------------------------------------------------- Drawing

/// The dialog, while it is open. `root` calls it for every window.
pub(crate) fn dialog(ui: &Ui, win: WindowId, look: Look, _cx: &mut Cx<Ui>, layer: &mut Vec<El>) {
    let Some(labels) = ui.window(win).map(|window| &window.labels) else {
        return;
    };
    let Some(Dialog { request }) = &labels.dialog else {
        return;
    };
    let form = &labels.form;
    let words = words(request);
    // The colour panel lies over the dialog.
    let mut above = Vec::new();
    let color = form.color(request.label.as_ref());

    let cancel = Button::new("label-cancel")
        .label("Cancel")
        .variant(Variant::Secondary)
        .disabled(form.is_saving)
        .on_press(move |ui: &mut Ui, _: &mut Tx| close(ui, win));
    let mut submit = Button::new("label-save")
        .label(if form.is_saving {
            words.saving
        } else {
            words.submit
        })
        .disabled(!can_save(ui, form, request))
        .on_press(move |ui: &mut Ui, _: &mut Tx| save(ui, win));
    if form.is_saving {
        submit = submit.start(spinner(look, 14.0).color(look.theme.primary_foreground));
    }

    let mut frame = Frame::new("label-dialog", words.title)
        .description(format!(
            "{} {}. The label also changes on the mail server.",
            words.description, request.account_id
        ))
        .width(448.0)
        .closable(!form.is_saving)
        .child(name_field(ui, win, look, form, request))
        .child(color_field(ui, win, look, form, &color, &mut above))
        .footer([cancel.build(look), submit.build(look)]);
    if form.is_saving {
        frame = frame.without_close_button();
    }
    if let Some(key) = form.focus_return {
        frame = frame.focus_return(key);
    }
    frame.build(
        look,
        true,
        move |ui: &mut Ui, _: &mut Tx| close(ui, win),
        layer,
    );
    layer.append(&mut above);
}

fn name_field(ui: &Ui, win: WindowId, look: Look, form: &Form, request: &Request) -> El {
    let is_taken = is_taken(ui, request, form.trimmed());
    let is_new = request.label.is_none();
    let input = Input::new(NAME, &form.name)
        .name("Name")
        .placeholder("Receipts")
        .spellcheck()
        .invalid(is_taken)
        .disabled(form.is_saving)
        .autofocus()
        .on_edit(move |ui: &mut Ui| &mut ui.window_mut(win).labels.form.name)
        .on_change(move |ui: &mut Ui, _| {
            let form = &mut ui.window_mut(win).labels.form;
            if is_new && form.chosen.is_none() {
                let color = form.color(None);
                form.picker.set(color.as_str());
            }
        })
        .on_submit(move |ui: &mut Ui, _| save(ui, win))
        .build(look);
    let error = is_taken
        .then(|| field::field_error(look, "A label with this name already exists.").font(font::XS));
    col()
        .items_stretch()
        .gap(6.0)
        .child(field::label(look, "Name").a11y_hidden())
        .child(input)
        .children(error)
}

fn color_field(
    ui: &Ui,
    win: WindowId,
    look: Look,
    form: &Form,
    color: &LabelBackground,
    above: &mut Vec<El>,
) -> El {
    let theme = look.theme;
    let name = match form.trimmed() {
        "" => "New label",
        name => name,
    };
    let preview = Badge::new(PREVIEW, name)
        .color(Some(&label_color(color)))
        .max_width(192.0)
        .shrink()
        .build(ui, win, look);
    let head = row()
        .items_center()
        .justify_between()
        .gap(12.0)
        .child(field::label(look, "Label color"))
        .child(
            row()
                .min_w(0.0)
                .shrink()
                .role("group")
                .label("Label preview:")
                .child(preview),
        );

    let trigger = Button::new("label-color")
        .variant(Variant::Outline)
        .name("Pick color")
        .grow()
        .disabled(form.is_saving)
        .start(swatch(look, form.picker.color()))
        .child(
            text(color.as_str().to_owned())
                .font(font::medium(font::XS_RELAXED).mono())
                .color(theme.foreground)
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .end(icon(&CHEVRON_DOWN, 14.0).color(theme.muted_foreground));
    let panel = color_panel(
        look,
        "label-color-panel",
        &form.picker,
        move |ui: &mut Ui| &mut ui.window_mut(win).labels.form.picker,
        move |ui: &mut Ui, hex, _| ui.window_mut(win).labels.form.choose(&hex),
    );
    let trigger = Popover::new("label-color", "Pick color")
        .align(Align::Start)
        .width(Some(256.0))
        .gap(8.0)
        .child(panel)
        .build(
            look,
            trigger,
            form.is_picking,
            move |ui: &mut Ui| &mut ui.window_mut(win).labels.form.is_picking,
            above,
        );
    let shuffle = Button::icon_only("label-color-random", "Random color", &SHUFFLE)
        .variant(Variant::Outline)
        .disabled(form.is_saving)
        .on_press(move |ui: &mut Ui, _: &mut Tx| {
            let color = random_label_color();
            let form = &mut ui.window_mut(win).labels.form;
            form.picker.set(color.as_str());
            form.chosen = Some(color);
        })
        .build(look)
        .help("Random color");
    col()
        .items_stretch()
        .gap(6.0)
        .role("group")
        .label("Label color")
        .child(head)
        .child(row().items_center().gap(6.0).child(trigger).child(shuffle))
}

#[cfg(test)]
pub(super) mod test_support {
    use super::*;

    /// Types a name into the open dialog and saves.
    pub fn save_as(ui: &mut Ui, win: WindowId, name: &str) {
        ui.window_mut(win).labels.form.name = TextEdit::new(name);
        save(ui, win);
    }
}
