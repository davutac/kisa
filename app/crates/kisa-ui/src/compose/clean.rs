//! Cleaning a draft up with AI.

use super::ai_model;
use super::letter::{Message, letter, letter_mut};
use super::versions::{self, Outcome, Source};
use crate::ui::Ui;
use kisa_contracts::AiCleanupRequest;

pub(crate) fn can_clean(ui: &Ui, message: Message) -> bool {
    let Some(letter) = letter(ui, message.into()) else {
        return false;
    };
    let has_text = match message {
        Message::New => !letter.has_blank_subject() || !letter.shown().is_empty,
        Message::Reply(_) => !letter.shown().is_empty,
    };
    has_text && letter.work.is_none() && ai_model::selection(&ui.data.ai).is_some()
}

pub(crate) fn clean(ui: &mut Ui, message: Message) {
    if !can_clean(ui, message) {
        return;
    }
    let model = ai_model::selection(&ui.data.ai);
    let asked = versions::begin(letter_mut(ui, message.into()), Source::Clean);
    let request = AiCleanupRequest {
        body: asked.body.clone(),
        instructions: None,
        model,
        subject: asked.subject.clone(),
    };
    let done = match message {
        Message::New => "Draft cleaned up",
        Message::Reply(_) => "Reply cleaned up",
    };
    ui.ask(
        message.win(),
        |service, done| service.cleanup_email_draft(request, done),
        move |ui, reply, tx| {
            let outcome = versions::answered(ui, message, &asked, reply, Some(done), tx);
            if let Outcome::Failed { error, .. } = outcome {
                ui.show_error(message.win(), error.message(), tx);
            }
        },
    );
}
