use kisa_contracts::EpochMs;
use kisa_text::utf16;

use super::{TemplateError, VariableContext, resolve_variable};
use crate::dates::{Dates, format_pattern};

const MAX_FORMAT_LENGTH: usize = 64;

/// The headings the variable picker lists variables under, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VariableGroup {
    DateAndTime,
    Composer,
}

impl VariableGroup {
    pub const ALL: [Self; 2] = [Self::DateAndTime, Self::Composer];

    pub const fn label(self) -> &'static str {
        match self {
            Self::DateAndTime => "Date and time",
            Self::Composer => "Composer",
        }
    }
}

/// One line of the variable picker.
#[derive(Clone, Copy, Debug)]
pub struct VariableInsertion {
    pub group: VariableGroup,
    pub label: &'static str,
    pub description: &'static str,
    /// What goes between the braces.
    pub expression: &'static str,
    /// Shown when the value is empty.
    empty_preview: &'static str,
}

impl VariableInsertion {
    /// What the variable would give now, or why it gives nothing.
    pub fn preview(&self, context: &VariableContext<'_>) -> String {
        match resolve_variable(self.expression, context) {
            Ok(value) if value.is_empty() => self.empty_preview.to_owned(),
            Ok(value) => value,
            Err(error) => error.to_string(),
        }
    }
}

/// Everything the variable picker offers, in order.
pub const fn variable_insertions() -> &'static [VariableInsertion] {
    INSERTIONS
}

const fn date(
    label: &'static str,
    expression: &'static str,
    description: &'static str,
) -> VariableInsertion {
    VariableInsertion {
        group: VariableGroup::DateAndTime,
        label,
        description,
        expression,
        empty_preview: "Empty value",
    }
}

const fn composer(
    label: &'static str,
    expression: &'static str,
    description: &'static str,
    empty_preview: &'static str,
) -> VariableInsertion {
    VariableInsertion {
        group: VariableGroup::Composer,
        label,
        description,
        expression,
        empty_preview,
    }
}

const ANY_FORMAT: &str = "Example; type any valid date-fns format";

const INSERTIONS: &[VariableInsertion] = &[
    date("Date", "date", "Localized date"),
    date("Date with format", "date:dd.MM.yyyy", ANY_FORMAT),
    date("Time", "time", "Localized time"),
    date("Time with format", "time:HH:mm", ANY_FORMAT),
    date("Date and time", "datetime", "Localized date and time"),
    date(
        "Date and time with format",
        "datetime:yyyy-MM-dd HH:mm",
        ANY_FORMAT,
    ),
    composer(
        "Account email",
        "account.email",
        "Account selected when the template is applied",
        "Current account when applied",
    ),
    composer(
        "Account name",
        "account.name",
        "Display name of the account selected when the template is applied",
        "Current account name when applied",
    ),
    composer(
        "To email",
        "to.email",
        "Available when there is exactly one To recipient",
        "Requires one To recipient",
    ),
];

pub(super) fn resolve(
    expression: &str,
    context: &VariableContext<'_>,
) -> Result<String, TemplateError> {
    let (name, format) = match expression.split_once(':') {
        Some((name, format)) => (name, Some(format)),
        None => (expression, None),
    };
    let has_braces = format.is_some_and(|format| format.contains(['{', '}']));

    match name {
        "date" | "time" | "datetime" | "account.email" | "account.name" | "to.email"
            if has_braces =>
        {
            Err(TemplateError::new(format!(
                "Invalid template variable: {expression}"
            )))
        }
        "date" => dated(format, context, Dates::medium_date),
        "time" => dated(format, context, Dates::short_time),
        "datetime" => dated(format, context, Dates::date_time),
        "account.email" => plain(name, format, context.account_email),
        "account.name" => plain(name, format, context.account_name),
        "to.email" => plain(name, format, context.to_email),
        _ => Err(TemplateError::new(format!(
            "Unknown template variable: {name}"
        ))),
    }
}

fn plain(name: &str, format: Option<&str>, value: Option<&str>) -> Result<String, TemplateError> {
    match format {
        None => Ok(value.unwrap_or_default().to_owned()),
        Some(_) => Err(TemplateError::new(format!(
            "{name} does not support a format"
        ))),
    }
}

fn dated(
    pattern: Option<&str>,
    context: &VariableContext<'_>,
    localized: fn(&Dates, EpochMs) -> String,
) -> Result<String, TemplateError> {
    let Some(pattern) = pattern else {
        return Ok(localized(context.dates, context.now));
    };

    if pattern.is_empty() {
        return Err(TemplateError::new("Date format cannot be empty"));
    }

    if utf16::is_longer_than(pattern, MAX_FORMAT_LENGTH) {
        return Err(TemplateError::new("Date format is too long"));
    }

    format_pattern(context.now, context.dates.time_zone(), pattern)
        .map_err(|_| TemplateError::new("Unsupported date format"))
}
