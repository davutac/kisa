//! Reusable full-composer presets.

use crate::ids::{AccountId, EpochMs, TemplateId};
use crate::mail::HtmlAndText;
use crate::validation::{Validity, none_empty, not_empty};

#[derive(Clone, PartialEq, Eq)]
pub struct TemplateInput {
    /// `None` for a template any account may use, which it also becomes when its account goes.
    pub account_id: Option<AccountId>,
    pub bcc: Vec<String>,
    pub body: HtmlAndText,
    pub cc: Vec<String>,
    pub id: TemplateId,
    pub name: String,
    pub subject: String,
    pub to: Vec<String>,
}

redacted_debug!(TemplateInput { id, account_id });

impl TemplateInput {
    pub fn validate(&self) -> Validity {
        not_empty(&self.name)?;
        none_empty(&self.to)?;
        none_empty(&self.cc)?;
        none_empty(&self.bcc)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Template {
    pub input: TemplateInput,
    pub created_at: EpochMs,
    pub updated_at: EpochMs,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TemplateChange {
    Upsert(Template),
    Remove { template_id: TemplateId },
}
