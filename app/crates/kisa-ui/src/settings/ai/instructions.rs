//! The user's own instructions to the AI: a row for each kind, and the dialog to edit them.

use super::super::rows::{FieldLook, build, field, quiet};
use super::super::target::Setting;
use super::{ai, change, current};
use crate::ui::Ui;
use kisa_contracts::{AiSettings, MAX_AI_INSTRUCTIONS_LENGTH};
use kisa_kit::ui::button::{Button, Variant};
use kisa_kit::ui::dialog::Dialog;
use kisa_kit::ui::input::Input;
use kisa_kit::ui::settings::SettingsRow;
use kisa_kit::{Look, font};
use kisa_shared::ai_instructions::{
    DEFAULT_CLEANUP_INSTRUCTIONS, DEFAULT_REPLY_INSTRUCTIONS, DEFAULT_SUMMARY_INSTRUCTIONS,
};
use rune::{El, TextEdit, Tx};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Reply,
    Cleanup,
    Summary,
}

pub(super) struct Editor {
    kind: Kind,
    edit: TextEdit,
}

impl Kind {
    fn title(self) -> &'static str {
        match self {
            Self::Reply => "Reply instructions",
            Self::Cleanup => "Draft cleanup instructions",
            Self::Summary => "Summary instructions",
        }
    }

    fn setting(self) -> Setting {
        match self {
            Self::Reply => Setting::ReplyInstructions,
            Self::Cleanup => Setting::CleanupInstructions,
            Self::Summary => Setting::SummaryInstructions,
        }
    }

    fn summary(self) -> &'static str {
        match self {
            Self::Reply => "Controls how AI-drafted replies should be written.",
            Self::Cleanup => "Controls how AI should improve a draft.",
            Self::Summary => "Controls what a summary of a conversation says, and how.",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Self::Reply => {
                "Set user instructions for writing replies. Kisa's task and output format are \
                 fixed system instructions. Clear the text to go back to Kisa's own."
            }
            Self::Cleanup => {
                "Set user instructions for cleaning up drafts. Kisa's task and output format are \
                 fixed system instructions. Clear the text to go back to Kisa's own."
            }
            Self::Summary => {
                "Set user instructions for summarizing conversations. Kisa's task and output \
                 format are fixed system instructions. Clear the text to go back to Kisa's own."
            }
        }
    }

    fn defaults(self) -> &'static str {
        match self {
            Self::Reply => DEFAULT_REPLY_INSTRUCTIONS,
            Self::Cleanup => DEFAULT_CLEANUP_INSTRUCTIONS,
            Self::Summary => DEFAULT_SUMMARY_INSTRUCTIONS,
        }
    }

    fn of(self, settings: &AiSettings) -> &str {
        match self {
            Self::Reply => &settings.reply_user_instructions,
            Self::Cleanup => &settings.cleanup_user_instructions,
            Self::Summary => &settings.summary_user_instructions,
        }
    }

    fn set(self, settings: &mut AiSettings, instructions: String) {
        match self {
            Self::Reply => settings.reply_user_instructions = instructions,
            Self::Cleanup => settings.cleanup_user_instructions = instructions,
            Self::Summary => settings.summary_user_instructions = instructions,
        }
    }
}

impl Editor {
    /// What to save. Kisa's own instructions are saved as none, so that they stay the current ones.
    fn instructions(&self) -> &str {
        match self.edit.text.trim() {
            text if text == self.kind.defaults() => "",
            text => text,
        }
    }
}

pub(super) fn row(ui: &Ui, look: Look, kind: Kind) -> El {
    let setting = kind.setting();
    let edit = Button::new(format!("{}-edit", setting.key()))
        .label("Edit")
        .name(format!("Edit {}", kind.title()))
        .variant(Variant::Secondary)
        .on_press(quiet(move |ui| open(ui, kind)))
        .build(look);
    let row = SettingsRow::new(look, kind.title())
        .description(look, kind.summary())
        .action(edit);
    build(ui, look, setting, row)
}

fn open(ui: &mut Ui, kind: Kind) {
    if let Some(settings) = current(ui) {
        let own = kind.of(settings);
        let is_blank = own.trim().is_empty();
        let edit = TextEdit::new(if is_blank { kind.defaults() } else { own });
        ai(ui).editor = Some(Editor { kind, edit });
    }
}

fn close(ui: &mut Ui, _: &mut Tx) {
    ai(ui).editor = None;
}

fn save(ui: &mut Ui, _: &mut Tx) {
    if let Some(editor) = ai(ui).editor.take() {
        change(ui, |settings| {
            editor.kind.set(settings, editor.instructions().to_owned());
        });
    }
}

/// The dialog, if one is being edited.
pub(super) fn open_dialog(ui: &Ui, look: Look, layer: &mut Vec<El>) {
    let Some(editor) = &ui.main().settings.view.ai.editor else {
        return;
    };
    let kind = editor.kind;
    let is_changed =
        current(ui).is_some_and(|settings| kind.of(settings).trim() != editor.instructions());
    let input = Input::new("ai-instructions-text", &editor.edit)
        .name(kind.title())
        .spellcheck()
        .placeholder(kind.defaults())
        .font(font::sized(12.0, font::leading::RELAXED).mono())
        .autofocus()
        .with(|field| {
            field.on_edit_opt(|ui: &mut Ui| ai(ui).editor.as_mut().map(|editor| &mut editor.edit))
        });
    let field = field(
        look,
        input,
        FieldLook {
            max: MAX_AI_INSTRUCTIONS_LENGTH,
            area: Some((288.0, (look.window.1 - 220.0).max(288.0))),
            ..FieldLook::default()
        },
    );
    Dialog::new("ai-instructions", kind.title())
        .description(kind.description())
        .width(576.0)
        .child(field)
        .footer([
            Button::new("ai-instructions-cancel")
                .label("Cancel")
                .variant(Variant::Secondary)
                .on_press(close)
                .build(look),
            Button::new("ai-instructions-save")
                .label("Save")
                .disabled(!is_changed)
                .on_press(save)
                .build(look),
        ])
        .build(look, true, close, layer);
}
