//! The dialog that records a command's keys. Nothing is changed before Save.

use super::super::rows::{BUTTON_SIDE, at_end};
use super::{cap, key_caps, shortcuts};
use crate::hotkeys::groups::Group;
use crate::hotkeys::keymap::MAX_KEYS;
use crate::hotkeys::{Command, Recorded, change_keymap, keys, record};
use crate::ui::Ui;
use kisa_contracts::MAX_BULK_THREADS;
use kisa_kit::icons::lucide::{PLUS, TRIANGLE_ALERT, X};
use kisa_kit::island::still;
use kisa_kit::paint::radius;
use kisa_kit::theme::pct;
use kisa_kit::ui::button::{Button, Size, Variant};
use kisa_kit::ui::dialog::{Dialog, dialog_description};
use kisa_kit::ui::surface::{field_fill, invalid_ring};
use kisa_kit::{Look, font, icons};
use rune::{El, Key, KeyEvent, ScrollSpec, Tx, col, el, row, text};

const KEY: &str = "shortcut-editor";

pub(super) struct Editor {
    command: Command,
    fields: Vec<Field>,
    /// Numbers the fields, so that each keeps its identity while others come and go.
    issued: u32,
    error: Option<Refused>,
}

struct Field {
    id: u32,
    /// `None` until something is recorded in it.
    binding: Option<String>,
}

/// A press that cannot be this command's shortcut. The field keeps what it had.
struct Refused {
    field: u32,
    /// `None` for a key that no shortcut can have.
    binding: Option<String>,
    message: &'static str,
}

impl Editor {
    fn new(command: Command, bindings: &[&str]) -> Self {
        let mut editor = Self {
            command,
            fields: Vec::new(),
            issued: 0,
            error: None,
        };
        editor.fill(bindings);
        editor
    }

    /// Shows these keys, or one empty field for none.
    fn fill(&mut self, bindings: &[&str]) {
        self.fields.clear();
        self.error = None;
        for binding in bindings {
            self.add(Some((*binding).to_owned()));
        }
        if bindings.is_empty() {
            self.add(None);
        }
    }

    fn add(&mut self, binding: Option<String>) {
        self.issued += 1;
        self.error = None;
        self.fields.push(Field {
            id: self.issued,
            binding,
        });
    }

    fn remove(&mut self, at: usize) {
        self.fields.remove(at);
        self.error = None;
        if self.fields.is_empty() {
            self.add(None);
        }
    }

    fn bindings(&self) -> Vec<String> {
        self.fields
            .iter()
            .filter_map(|field| field.binding.clone())
            .collect()
    }

    fn has_blank(&self) -> bool {
        self.fields.iter().any(|field| field.binding.is_none())
    }

    fn can_save(&self, ui: &Ui) -> bool {
        let bindings = self.bindings();
        ui.keymap.keys(self.command) != bindings
            && self.error.is_none()
            && !(self.has_blank() && !bindings.is_empty())
    }
}

fn field_key(id: u32) -> String {
    format!("{KEY}-field-{id}")
}

pub(super) fn open(ui: &mut Ui, command: Command, tx: &mut Tx) {
    let editor = Editor::new(command, &ui.keymap.keys(command));
    focus(&editor, 0, tx);
    shortcuts(ui).editor = Some(editor);
}

fn focus(editor: &Editor, at: usize, tx: &mut Tx) {
    if let Some(field) = editor.fields.get(at) {
        tx.focus_when_shown(field_key(field.id), true);
    }
}

/// Changes the open editor, if it is still that.
fn edit(change: impl Fn(&mut Editor, &mut Tx) + 'static) -> impl Fn(&mut Ui, &mut Tx) + 'static {
    move |ui, tx| {
        if let Some(editor) = &mut shortcuts(ui).editor {
            change(editor, tx);
        }
    }
}

fn save(ui: &mut Ui, _: &mut Tx) {
    let Some(editor) = shortcuts(ui).editor.take() else {
        return;
    };
    if editor.can_save(ui) {
        change_keymap(ui, |keymap| {
            keymap.assign(editor.command, editor.bindings());
        });
    } else {
        shortcuts(ui).editor = Some(editor);
    }
}

/// Records a press in a field. Escape and Tab keep their meaning.
fn press(ui: &mut Ui, id: u32, event: &KeyEvent, tx: &mut Tx) -> bool {
    if matches!(event.key, Key::Escape | Key::Tab) {
        return false;
    }
    let recorded = match record(event, tx) {
        Recorded::Waiting => return true,
        Recorded::Unsupported => None,
        Recorded::Binding(binding) => Some(binding),
    };
    let Some(mut editor) = shortcuts(ui).editor.take() else {
        return true;
    };
    let tried: Vec<String> = editor
        .fields
        .iter()
        .filter_map(|field| {
            if field.id == id {
                Some(recorded.clone().unwrap_or_default())
            } else {
                field.binding.clone()
            }
        })
        .collect();
    editor.error = ui
        .keymap
        .problem(editor.command, &tried)
        .map(|message| Refused {
            field: id,
            binding: recorded.clone(),
            message,
        });
    if editor.error.is_none()
        && let Some(field) = editor.fields.iter_mut().find(|field| field.id == id)
    {
        field.binding = recorded;
    }
    shortcuts(ui).editor = Some(editor);
    true
}

// ---------------------------------------------------------------- The dialog

pub(super) fn dialog(ui: &Ui, look: Look, editor: &Editor, layer: &mut Vec<El>) {
    let theme = look.theme;
    let command = editor.command;
    let platform = ui.keymap.platform();
    let label = command.label();
    let bindings = editor.bindings();
    let conflicts = if editor.error.is_some() {
        Vec::new()
    } else {
        ui.keymap.conflicts(command, &bindings)
    };

    let head = col()
        .items_stretch()
        .gap(4.0)
        .child(
            text(Group::of(command).label())
                .font(font::XS)
                .color(theme.muted_foreground),
        )
        .child(
            text(label)
                .font(font::medium(font::sized(16.0, font::leading::NORMAL)))
                .color(theme.popover_foreground)
                .wrap()
                .role("heading")
                .level(2),
        )
        .child(dialog_description(
            look,
            "Press a new shortcut in a field. Press Escape to cancel.",
        ));

    let mut body = col()
        .key("shortcut-editor-body")
        .items_stretch()
        .gap(8.0)
        // Room for the rings, which the scroller would cut.
        .padding(4.0)
        .mx(-4.0)
        .my(-4.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .children(
            editor
                .fields
                .iter()
                .enumerate()
                .map(|(at, field)| self::field(ui, look, editor, at, field)),
        )
        .child(actions(look, editor, command, &bindings, platform));

    let defaults = command.default_keys(platform);
    body = body.child(
        row()
            .items_center()
            .flex_wrap()
            .gap(8.0)
            .pt(13.0)
            .child(
                el().pin(Some(0.0), Some(0.0), None, Some(0.0))
                    .h(1.0)
                    .fill(theme.border)
                    .inert(),
            )
            .child(muted(look, "Default"))
            .child(key_caps(
                look,
                defaults
                    .iter()
                    .map(|binding| keys::format(binding, platform)),
                false,
            )),
    );
    if let Some(error) = &editor.error {
        let mut line = row()
            .items_center()
            .gap(6.0)
            .role("alert")
            .label(error.message);
        if let Some(binding) = &error.binding {
            line = line.child(
                row()
                    .h(20.0)
                    .min_w(20.0)
                    .px(6.0)
                    .items_center()
                    .justify_center()
                    .radius(radius::MD.min(10.0))
                    .fill(theme.muted)
                    .child(
                        text(keys::format(binding, platform))
                            .font(font::medium(font::XS))
                            .color(theme.destructive),
                    ),
            );
        }
        body = body.child(
            line.child(
                text(error.message)
                    .font(font::XS_RELAXED)
                    .color(theme.destructive)
                    .wrap()
                    .shrink()
                    .min_w(0.0),
            ),
        );
    }
    if !conflicts.is_empty() {
        let title = if conflicts.len() == 1 {
            "Reassigning will remove this shortcut"
        } else {
            "Reassigning will remove these shortcuts"
        };
        body =
            body.child(
                col()
                    .items_stretch()
                    .gap(8.0)
                    .padding(13.0)
                    .radius(radius::LG)
                    .fill(pct(theme.muted, 0.5))
                    .border(1.0, theme.border)
                    .role("status")
                    .label(title)
                    .child(
                        row()
                            .items_center()
                            .gap(8.0)
                            .child(
                                icons::stroke(&TRIANGLE_ALERT, 14.0, 2.0)
                                    .color(theme.popover_foreground)
                                    .a11y_hidden(),
                            )
                            .child(
                                text(title)
                                    .font(font::medium(font::XS_RELAXED))
                                    .color(theme.popover_foreground),
                            ),
                    )
                    .child(col().items_stretch().gap(6.0).role("list").children(
                        conflicts.iter().map(|conflict| {
                            row()
                                .items_center()
                                .gap(8.0)
                                .role("listitem")
                                .child(cap(look, keys::format(&conflict.binding, platform)))
                                .child(
                                    text(conflict.command.label())
                                        .font(font::XS_RELAXED)
                                        .color(theme.popover_foreground),
                                )
                                .child(at_end(muted(look, Group::of(conflict.command).label())))
                        }),
                    )),
            );
    }
    let note = command_note(ui, command).or_else(|| {
        (editor.error.is_none() && conflicts.is_empty())
            .then(|| text_field_note(ui, command, &bindings))
            .flatten()
    });
    body = body.children(note.map(|note| muted(look, &note).wrap()));

    let save_label = if conflicts.is_empty() {
        "Save"
    } else {
        "Reassign"
    };
    let height = look.window.1 - 32.0;
    Dialog::new(KEY, label)
        .hide_title()
        .without_close_button()
        .width(448.0)
        .padding(20.0)
        .gap(20.0)
        .child(
            col()
                .items_stretch()
                .gap(20.0)
                .max_h(height - 40.0 - 48.0)
                .min_h(0.0)
                .child(head)
                .child(body),
        )
        .footer([
            Button::new("shortcut-editor-cancel")
                .label("Cancel")
                .variant(Variant::Secondary)
                .on_press(close)
                .build(look),
            Button::new("shortcut-editor-save")
                .label(save_label)
                .disabled(!editor.can_save(ui))
                .on_press(save)
                .build(look),
        ])
        .build(look, true, close, layer);
}

fn close(ui: &mut Ui, _: &mut Tx) {
    shortcuts(ui).editor = None;
}

fn muted(look: Look, label: &str) -> El {
    text(label.to_owned())
        .font(font::XS_RELAXED)
        .color(look.theme.muted_foreground)
}

/// Not a text field: every key pressed in it is the shortcut.
fn field(ui: &Ui, look: Look, editor: &Editor, at: usize, field: &Field) -> El {
    let theme = look.theme;
    let id = field.id;
    let platform = ui.keymap.platform();
    let shown = field
        .binding
        .as_deref()
        .map(|binding| keys::format(binding, platform));
    let placeholder = if editor.fields.iter().all(|field| field.binding.is_none()) {
        "Unassigned"
    } else {
        "Press shortcut"
    };
    let is_refused = editor.error.as_ref().is_some_and(|error| error.field == id);
    let name = format!("Shortcut {} for {}", at + 1, editor.command.label());
    let mut face = row()
        .key(field_key(id))
        .h(40.0)
        .grow(1.0)
        .min_w(0.0)
        .items_center()
        .justify_center()
        .radius(radius::MD)
        .fill(field_fill(look))
        .focusable(true)
        .focus_on_press()
        .focus_ring(2.0, 0.0, theme.ring)
        .focus_ring_always()
        .role("textbox")
        .label(format!(
            "{name}, {}",
            shown.as_deref().unwrap_or(placeholder)
        ))
        .on_key(move |ui: &mut Ui, event: &KeyEvent, tx: &mut Tx| press(ui, id, event, tx))
        .child(
            text(shown.clone().unwrap_or_else(|| placeholder.to_owned()))
                .font(font::medium(font::SM))
                .color(if shown.is_some() {
                    theme.foreground
                } else {
                    theme.muted_foreground
                })
                .a11y_hidden(),
        );
    if is_refused {
        face = face
            .border(1.0, theme.destructive)
            .box_shadow(rune::Shadow {
                x: 0.0,
                y: 0.0,
                blur: 0.0,
                spread: 2.0,
                color: invalid_ring(look),
                inset: false,
            });
    }
    let mut line = row().items_center().gap(8.0).child(still(face));
    let is_only = editor.fields.len() == 1;
    if !is_only || shown.is_some() {
        let name = match &shown {
            Some(shown) => format!("Unassign {shown}"),
            None => "Remove empty shortcut".to_owned(),
        };
        let button = if is_only {
            Button::new("shortcut-editor-unassign")
                .label("Unassign")
                .name(name)
        } else {
            Button::icon_only(format!("shortcut-editor-remove-{id}"), name, &X).size(Size::Icon)
        };
        let button = button
            .variant(Variant::Ghost)
            .on_press(edit(move |editor, tx| {
                if let Some(at) = editor.fields.iter().position(|field| field.id == id) {
                    editor.remove(at);
                    focus(editor, at.saturating_sub(1), tx);
                }
            }))
            .build(look);
        line = line.child(if is_only {
            button
        } else if shown.is_some() {
            button.help("Unassign shortcut")
        } else {
            button.help("Remove empty shortcut")
        });
    }
    line
}

fn actions(
    look: Look,
    editor: &Editor,
    command: Command,
    bindings: &[String],
    platform: keys::Platform,
) -> El {
    let defaults = command.default_keys(platform);
    let can_reset = defaults != bindings
        || editor.error.is_some()
        || editor.fields.len() != bindings.len().max(1);
    let mut actions = row().items_center().justify_between().gap(8.0).child(
        Button::new("shortcut-editor-add")
            .label("Add shortcut")
            .variant(Variant::Ghost)
            .icon(&PLUS)
            .px(BUTTON_SIDE)
            .disabled(editor.fields.len() == MAX_KEYS || editor.has_blank())
            .on_press(edit(|editor, tx| {
                editor.add(None);
                focus(editor, editor.fields.len() - 1, tx);
            }))
            .build(look),
    );
    if can_reset {
        actions = actions.child(
            Button::new("shortcut-editor-reset")
                .label("Reset to default")
                .variant(Variant::Ghost)
                .on_press(edit(move |editor, tx| {
                    editor.fill(command.default_keys(platform));
                    focus(editor, 0, tx);
                }))
                .build(look),
        );
    }
    actions
}

// ---------------------------------------------------------------- Notes

/// What a command does beyond its name.
fn command_note(ui: &Ui, command: Command) -> Option<String> {
    use Command as C;
    const ARROWS: &str = "Arrow keys still navigate a focused mail list.";
    const ENTER: &str = "Enter still activates a focused button in the mail list.";
    let note = match command {
        C::ComposerClean | C::ThreadComposerClean => {
            "Sends the subject and draft text to your configured AI provider for editing."
        }
        C::ComposerDiscard => {
            "Also discards a highlighted stash or the scheduled email being edited."
        }
        C::ComposerStash => "Opens Stash on a blank draft and saves edits to scheduled mail.",
        C::ComposerSend => "Uses Send now, even when a delivery time is selected.",
        C::ComposerSchedule => "Opens the schedule menu or confirms the selected time.",
        C::ComposerClearSchedule => {
            "Removes the selected send time from a new draft. It doesn’t cancel scheduled mail."
        }
        C::ComposerOpenStash => "Opens the picker when you have stashed drafts.",
        C::MailboxSelectAll => {
            let most = ui.clock.locale().number(MAX_BULK_THREADS as u64);
            return Some(format!(
                "Selects up to {most} loaded conversations. New arrivals stay unselected."
            ));
        }
        C::MailboxNextThread
        | C::MailboxPreviousThread
        | C::ScheduledNext
        | C::ScheduledPrevious => ARROWS,
        C::MailboxOpenThread | C::ScheduledOpen => ENTER,
        C::MailboxReload => {
            "Reloads the local list or retries a failed page. Mail sync runs separately."
        }
        C::MailboxTrashThread | C::ThreadTrashThread => {
            "In Spam or Trash, this asks for confirmation before deleting permanently."
        }
        C::ThreadCategorize => "Uses your configured AI provider to suggest and apply labels.",
        C::ThreadSummarize => {
            "Sends the conversation to your configured AI provider, then shows or hides its summary."
        }
        C::ThreadCopyMessage => "Copies the selected message when it’s expanded.",
        C::ThreadToggleMessageColors => {
            "Switches the selected message between its original colors and dark mode when available."
        }
        C::ThreadNextConversation | C::ThreadPreviousConversation => {
            "Moves through the list in the main window."
        }
        C::ThreadReplyAllToMessage => {
            "Available when the selected message has at least two people to reply to. Bcc \
             recipients are excluded."
        }
        C::ThreadDiscardDraft => "Asks before deleting the saved reply or forward.",
        C::ComposerCreateEmail => {
            "Opens the AI writing prompt. Sends your notes and the subject to your configured AI \
             provider."
        }
        C::ThreadComposerCreateReply => "Opens the AI writing prompt in an empty reply.",
        C::ThreadComposerDiscard => "Asks before deleting the reply or forward.",
        _ => return None,
    };
    Some(note.to_owned())
}

/// Says which of the keys work while typing, if not all of them do.
fn text_field_note(ui: &Ui, command: Command, bindings: &[String]) -> Option<String> {
    let platform = ui.keymap.platform();
    let allowed: Vec<String> = bindings
        .iter()
        .filter(|binding| keys::works_in_text(command, binding))
        .map(|binding| keys::format(binding, platform))
        .collect();
    if allowed.len() == bindings.len() {
        None
    } else if allowed.is_empty() {
        Some("Use this shortcut outside text fields.".to_owned())
    } else {
        Some(format!("In text fields, use {}.", allowed.join(" or ")))
    }
}
