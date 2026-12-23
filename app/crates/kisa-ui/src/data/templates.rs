//! The user's templates, by name.

use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{Template, TemplateChange, TemplateId};
use kisa_text::collate::{Collation, CollationOptions, Sensitivity};

#[derive(Default)]
pub struct Templates {
    list: Vec<Template>,
    is_loaded: bool,
    /// Changes that arrived before the list did, and are newer than it.
    early: Vec<TemplateChange>,
}

impl Templates {
    pub fn all(&self) -> &[Template] {
        &self.list
    }

    pub fn get(&self, id: &TemplateId) -> Option<&Template> {
        self.list.iter().find(|template| template.input.id == *id)
    }

    pub fn is_loading(&self) -> bool {
        !self.is_loaded
    }

    fn apply(&mut self, change: TemplateChange, order: &Collation) {
        match change {
            TemplateChange::Remove { template_id } => {
                self.list
                    .retain(|template| template.input.id != template_id);
            }
            TemplateChange::Upsert(template) => {
                self.list
                    .retain(|other| other.input.id != template.input.id);
                self.list.push(template);
                self.sort(order);
            }
        }
    }

    fn sort(&mut self, order: &Collation) {
        self.list.sort_by(|one, other| {
            order
                .compare(&one.input.name, &other.input.name)
                .then_with(|| one.input.id.cmp(&other.input.id))
        });
    }
}

/// The order templates are listed in: names without regard to case or accents.
pub fn name_order(ui: &Ui) -> Collation {
    Collation::new(
        ui.clock.locale().tag(),
        CollationOptions {
            sensitivity: Sensitivity::Base,
            numeric: false,
        },
    )
}

pub(crate) fn load(ui: &Ui) {
    ui.ask(
        MAIN,
        |service, done| service.list_templates(done),
        |ui, reply, tx| {
            let order = name_order(ui);
            match reply {
                Ok(list) => {
                    ui.data.templates.list = list;
                    ui.data.templates.sort(&order);
                }
                Err(error) => ui.show_error(MAIN, error.message().to_owned(), tx),
            }
            ui.data.templates.is_loaded = true;
            for change in std::mem::take(&mut ui.data.templates.early) {
                ui.data.templates.apply(change, &order);
            }
        },
    );
}

pub(crate) fn changed(ui: &mut Ui, change: TemplateChange) {
    if ui.data.templates.is_loaded {
        let order = name_order(ui);
        ui.data.templates.apply(change, &order);
    } else {
        ui.data.templates.early.push(change);
    }
}
