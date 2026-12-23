//! Variables in composer templates: `{{date}}`, `{{account.email}}` and the like.

mod suggestions;
mod variables;

pub use suggestions::{MAX_TEMPLATE_SUGGESTIONS, template_suggestions};
pub use variables::{VariableGroup, VariableInsertion, variable_insertions};

use kisa_contracts::EpochMs;

use crate::dates::Dates;

const OPEN: &str = "{{";
const CLOSE: &str = "}}";

/// What variables take their values from. A value that is absent reads as empty.
#[derive(Clone, Copy, Debug)]
pub struct VariableContext<'a> {
    pub account_email: Option<&'a str>,
    pub account_name: Option<&'a str>,
    /// Given only when there is exactly one To recipient.
    pub to_email: Option<&'a str>,
    pub now: EpochMs,
    pub dates: &'a Dates,
}

/// Why a template cannot be saved or applied, in the words the user sees. It names a variable the
/// user typed, so it is for the screen and not for a log.
#[derive(Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct TemplateError {
    message: String,
}

kisa_contracts::redacted_debug!(TemplateError {});

impl TemplateError {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

/// The text with every variable replaced by its value.
pub fn resolve_template_text(
    source: &str,
    context: &VariableContext<'_>,
) -> Result<String, TemplateError> {
    let mut resolved = String::with_capacity(source.len());
    let mut rest = source;

    loop {
        let opening = rest.find(OPEN);

        if rest
            .find(CLOSE)
            .is_some_and(|closing| opening.is_none_or(|opening| closing < opening))
        {
            return Err(TemplateError::new(
                "Unexpected template variable closing braces",
            ));
        }

        let Some(opening) = opening else {
            resolved.push_str(rest);
            return Ok(resolved);
        };

        resolved.push_str(&rest[..opening]);
        let inside = &rest[opening + OPEN.len()..];
        let closing = inside
            .find(CLOSE)
            .ok_or_else(|| TemplateError::new("Unclosed template variable"))?;
        let expression = &inside[..closing];

        if expression.contains(OPEN) {
            return Err(TemplateError::new(
                "Nested template variables are not supported",
            ));
        }

        resolved.push_str(&resolve_variable(expression, context)?);
        rest = &inside[closing + CLOSE.len()..];
    }
}

/// The value of one variable, written without its braces: `date:dd.MM.yyyy`.
pub fn resolve_variable(
    expression: &str,
    context: &VariableContext<'_>,
) -> Result<String, TemplateError> {
    variables::resolve(expression, context)
}

/// Whether a template's text can be saved. Which patterns a date accepts depends on neither the
/// moment nor the language.
pub fn validate_template_text(source: &str) -> Result<(), TemplateError> {
    let dates = Dates::new(crate::dates::Locale::default(), jiff::tz::TimeZone::UTC);
    let context = VariableContext {
        account_email: None,
        account_name: None,
        to_email: None,
        now: 0,
        dates: &dates,
    };

    resolve_template_text(source, &context).map(|_| ())
}
