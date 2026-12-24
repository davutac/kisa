//! Letting AI write the reply, from the conversation and what the user wants said.

use super::session;
use crate::compose::ai_model;
use crate::compose::letter::{Place, Work, letter, letter_for};
use crate::ui::Ui;
use crate::windows::WindowId;
use kisa_contracts::{AiReplyRequest, DraftKind};
use kisa_kit::ui::toast::{Toast, ToastKind};
use kisa_text::whitespace::trim;
use rune::TextEdit;

/// The popover that asks what the reply should say.
pub(crate) struct Create {
    pub is_open: bool,
    pub instructions: TextEdit,
}

impl Default for Create {
    fn default() -> Self {
        Self {
            is_open: false,
            instructions: TextEdit::new(""),
        }
    }
}

pub(crate) fn can_create(ui: &Ui, win: WindowId) -> bool {
    let Some(letter) = letter(ui, Place::Reply(win)) else {
        return false;
    };
    session::has_draft(ui, win)
        && letter.kind() != DraftKind::Forward
        && !letter.is_busy()
        && ai_model::selection(&ui.data.ai).is_some()
}

pub(crate) fn create(ui: &mut Ui, win: WindowId) {
    if !can_create(ui, win) {
        return;
    }
    let Some(key) = ui.reader(win).map(|reader| reader.key().clone()) else {
        return;
    };
    let model = ai_model::selection(&ui.data.ai);
    let state = &mut ui.reader_mut(win).reply;
    state.create.is_open = false;
    let instructions = trim(&state.create.instructions.text).to_owned();
    state.letter.work = Some(Work::Creating);
    let stamp = state.letter.stamp();
    let request = AiReplyRequest {
        key,
        instructions: Some(instructions).filter(|text| !text.is_empty()),
        model,
    };
    ui.ask(
        win,
        |service, done| service.generate_email_reply(request, done),
        move |ui, reply, tx| {
            // The reply was discarded or its conversation closed.
            let Some(letter) = letter_for(ui, Place::Reply(win), stamp) else {
                return;
            };
            letter.work = None;
            match reply {
                Ok(created) => {
                    letter.edit_body(|doc| doc.replace_content(&created));
                    letter.clean.reset();
                    ui.reader_mut(win).reply.create.instructions = TextEdit::new("");
                    ui.toast(win, Toast::new(ToastKind::Success, "Reply created"), tx);
                    super::changed(ui, win, tx);
                }
                Err(error) => ui.show_error(win, error.message(), tx),
            }
        },
    );
}
