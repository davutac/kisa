//! What the page does with templates. Each names the one it was asked for by its id: an answer that
//! comes later must not touch another that is in the form by then.

use super::form::{self, input_of};
use super::sidebar;
use crate::compose::letter::Place;
use crate::compose::people::{self, Field};
use crate::data::templates as data;
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{Reply, Template, TemplateChange, TemplateId, TemplateInput};
use kisa_kit::ui::confirm::Question;
use kisa_kit::ui::input::put_text;
use kisa_kit::ui::toast::{Toast, ToastKind};
use kisa_text::whitespace::trim;
use rune::Tx;

// ---------------------------------------------------------------- What is in the form

/// Runs `then` with whether the form may go: at once if nothing in it would be lost, or else once the
/// user has said.
pub(super) fn let_go(
    ui: &mut Ui,
    tx: &mut Tx,
    then: impl FnOnce(&mut Ui, bool, &mut Tx) + 'static,
) {
    let state = &ui.main().templates;
    if !state.is_dirty() {
        then(ui, true, tx);
        return;
    }
    let name = match trim(&state.name.text) {
        "" => "Untitled template",
        name => name,
    };
    let question = Question::new("Discard unsaved changes?")
        .subject(name)
        .description("Your unsaved changes will be lost.")
        .confirm_label("Discard changes")
        .cancel_label("Keep editing")
        .destructive()
        .on_answer(then);
    ui.window_mut(MAIN).confirms.ask(question);
}

pub(super) fn choose(ui: &mut Ui, id: TemplateId, tx: &mut Tx) {
    let_go(ui, tx, move |ui, may_go, tx| {
        // It may have been deleted elsewhere while the question was open.
        let chosen = ui.data.templates.get(&id).filter(|_| may_go);
        if let Some(input) = chosen.map(|template| input_of(ui, template)) {
            ui.main_mut().templates.put(input, false);
            sidebar::reveal(ui, tx);
        }
    });
}

pub(super) fn create(ui: &mut Ui, tx: &mut Tx) {
    let_go(ui, tx, |ui, may_go, tx| {
        if may_go {
            ui.main_mut().templates.put(form::empty(), true);
            tx.focus(Place::Template.key("name"), true);
        }
    });
}

/// The templates whose name has what is typed into the search.
pub(super) fn found(ui: &Ui) -> impl Iterator<Item = &Template> {
    let query = trim(&ui.main().templates.query.text).to_lowercase();
    let all = ui.data.templates.all().iter();
    all.filter(move |template| template.input.name.to_lowercase().contains(&query))
}

/// Goes to the template under or over the open one. With none open it starts at an end.
pub(super) fn step(ui: &mut Ui, by: isize, tx: &mut Tx) {
    let ids: Vec<&TemplateId> = found(ui).map(|template| &template.input.id).collect();
    let Some(last) = ids.len().checked_sub(1) else {
        return;
    };
    let open = ui.main().templates.open_id();
    let to = match ids.iter().position(|id| Some(*id) == open) {
        Some(at) => at.saturating_add_signed(by).min(last),
        None if by > 0 => 0,
        None => last,
    };
    if Some(ids[to]) != open {
        let id = ids[to].clone();
        choose(ui, id, tx);
    }
}

/// Without changes the form shows what is saved, whoever saved it. With changes it keeps them: the
/// user's own work wins.
pub(super) fn follow(ui: &mut Ui) {
    let state = &ui.main().templates;
    let Some(open) = &state.open else {
        return;
    };
    if state.is_dirty() {
        return;
    }
    let latest = ui.data.templates.get(&open.id);
    match latest.map(|template| input_of(ui, template)) {
        None => ui.main_mut().templates.drop_form(),
        Some(latest) if open.original.as_ref() != Some(&latest) => {
            ui.main_mut().templates.put(latest, false);
        }
        Some(_) => {}
    }
}

// ---------------------------------------------------------------- Saving

pub(super) fn save(ui: &mut Ui, tx: &mut Tx) {
    let state = &ui.main().templates;
    if state.is_saving || !state.is_dirty() {
        return;
    }
    // An address still being typed belongs to the template. One that is none must not get lost.
    if !people::commit_all(ui, Place::Template, false, tx) {
        let letter = &ui.main().templates.letter;
        let wrong = Field::ALL
            .into_iter()
            .find(|field| people::recipients(letter, *field).is_invalid);
        if let Some(field) = wrong {
            people::focus(ui, Place::Template, field, tx);
        }
        return;
    }
    let Some(submitted) = ui.main().templates.current() else {
        return;
    };
    let name_error = form::name_error(ui, &submitted);
    ui.main_mut().templates.name_error = name_error;
    if name_error.is_some() {
        return;
    }
    if let Some(error) = form::text_error(&submitted) {
        ui.show_error(MAIN, error, tx);
        return;
    }
    let mut input = submitted.clone();
    trim(&submitted.name).clone_into(&mut input.name);
    // The account may have been disconnected while the form was open.
    input
        .account_id
        .take_if(|account_id| !ui.data.accounts.contains(account_id));
    ui.main_mut().templates.is_saving = true;
    ui.ask(
        MAIN,
        |service, done| service.save_template(input, done),
        move |ui, reply, tx| saved(ui, submitted, reply, tx),
    );
}

fn saved(ui: &mut Ui, submitted: TemplateInput, reply: Reply<Template>, tx: &mut Tx) {
    ui.main_mut().templates.is_saving = false;
    let template = match reply {
        Ok(template) => template,
        Err(error) => {
            ui.show_error(MAIN, error.message(), tx);
            return;
        }
    };
    let input = input_of(ui, &template);
    data::changed(ui, TemplateChange::Upsert(template));
    let state = &mut ui.main_mut().templates;
    // Typing may have gone on, and is then still unsaved.
    let is_unchanged = state.current().as_ref() == Some(&submitted);
    if let Some(open) = state.open.as_mut().filter(|open| open.id == input.id) {
        let name = input.name.clone();
        open.untouched = TemplateInput {
            name: name.clone(),
            account_id: input.account_id.clone(),
            ..submitted
        };
        if is_unchanged {
            put_text(&mut state.name, name);
            state.letter.account_id.clone_from(&input.account_id);
        }
        open.original = Some(input);
    }
    ui.toast(MAIN, Toast::new(ToastKind::Success, "Template saved"), tx);
}

// ---------------------------------------------------------------- Deleting

/// Whether the template in the form can be deleted: it is a saved one, and nothing is on its way.
pub(super) fn can_delete(ui: &Ui) -> bool {
    let state = &ui.main().templates;
    state.open.is_some() && !state.is_new() && !state.is_saving
}

pub(super) fn ask_to_delete(ui: &mut Ui) {
    let open = ui.main().templates.open.as_ref();
    let Some(original) = open.and_then(|open| open.original.as_ref()) else {
        return;
    };
    let id = original.id.clone();
    let question = Question::new("Delete template?")
        .subject(original.name.clone())
        .description("The template will be permanently deleted. This action cannot be undone.")
        .confirm_label("Delete forever")
        .destructive()
        .on_answer(move |ui: &mut Ui, yes, _| answered_delete(ui, id, yes));
    ui.window_mut(MAIN).confirms.ask(question);
}

pub(super) fn answered_delete(ui: &mut Ui, id: TemplateId, yes: bool) {
    if !yes {
        return;
    }
    let asked = id.clone();
    ui.ask(
        MAIN,
        |service, done| service.delete_template(asked, done),
        move |ui, reply, tx| {
            if let Err(error) = reply {
                ui.show_error(MAIN, error.message(), tx);
                return;
            }
            let state = &mut ui.main_mut().templates;
            if state.open_id() == Some(&id) {
                state.drop_form();
            }
            data::changed(ui, TemplateChange::Remove { template_id: id });
            let toast = Toast::new(ToastKind::Success, "Template deleted");
            ui.toast(MAIN, toast, tx);
        },
    );
}
