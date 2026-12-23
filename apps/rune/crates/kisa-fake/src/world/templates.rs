//! Composer templates.

use kisa_contracts::{
    AccountId, KisaEvent, Reply, Template, TemplateChange, TemplateId, TemplateInput, UserError,
    fallback,
};
use kisa_shared::template::validate_template_text;
use kisa_text::whitespace::trim;

use super::FakeWorld;

fn sort(templates: &mut [Template]) {
    templates.sort_by(|left, right| {
        (&left.input.name, &left.input.id).cmp(&(&right.input.name, &right.input.id))
    });
}

impl FakeWorld {
    pub fn save_template(&mut self, mut input: TemplateInput) -> Reply<Template> {
        input.name = trim(&input.name).to_owned();

        if input.name.is_empty() {
            return Err("Template name is required".into());
        }

        for text in [&input.subject, &input.body.text] {
            validate_template_text(text).map_err(|error| UserError::new(error.to_string()))?;
        }

        let is_connected = input
            .account_id
            .as_ref()
            .is_none_or(|account_id| self.has_account(account_id));
        let is_name_taken = self.templates.iter().any(|template| {
            template.input.id != input.id
                && template.input.name.to_lowercase() == input.name.to_lowercase()
        });

        if !is_connected || is_name_taken {
            return Err(fallback::SAVE_TEMPLATE.into());
        }

        let now = self.now();
        let existing = self
            .templates
            .iter()
            .position(|template| template.input.id == input.id)
            .map(|index| self.templates.remove(index));
        let template = Template {
            created_at: existing.map_or(now, |existing| existing.created_at),
            input,
            updated_at: now,
        };
        self.templates.push(template.clone());
        sort(&mut self.templates);
        self.emit(KisaEvent::TemplateChanged(TemplateChange::Upsert(
            template.clone(),
        )));

        Ok(template)
    }

    pub fn delete_template(&mut self, template_id: &TemplateId) -> Reply<()> {
        let count = self.templates.len();
        self.templates
            .retain(|template| template.input.id != *template_id);

        if self.templates.len() < count {
            self.emit(KisaEvent::TemplateChanged(TemplateChange::Remove {
                template_id: template_id.clone(),
            }));
        }

        Ok(())
    }

    /// The account's templates stay and belong to no account. Every template is announced again.
    pub(super) fn detach_templates_of(&mut self, account_id: &AccountId) {
        for template in &mut self.templates {
            template
                .input
                .account_id
                .take_if(|owner| *owner == *account_id);
        }

        for template in self.templates.clone() {
            self.emit(KisaEvent::TemplateChanged(TemplateChange::Upsert(template)));
        }
    }
}
