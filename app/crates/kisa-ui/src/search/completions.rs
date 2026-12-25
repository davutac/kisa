//! What the bar offers for the word being typed: the operators, the values of one, or the people one
//! writes with.

use super::query::{Draft, FIELDS, STATES};
use jiff::ToSpan;
use jiff::civil::Date;
use kisa_contracts::{AddressRole, SearchField, SearchFilter, SenderSuggestion};
use kisa_shared::dates::Dates;

pub(super) struct Completions {
    pub heading: &'static str,
    /// Said when there are no items.
    pub empty: Option<&'static str>,
    pub items: Vec<Completion>,
}

pub(super) struct Completion {
    pub id: String,
    pub field: SearchField,
    pub label: String,
    pub detail: Option<String>,
    /// How many messages this address has.
    pub count: Option<String>,
    pub does: Completes,
}

#[derive(Clone)]
pub(super) enum Completes {
    /// Writes the operator, for its value to follow.
    Field(SearchField),
    /// Finishes the operator being typed.
    Filter(SearchFilter),
}

pub(super) fn role(field: SearchField) -> Option<AddressRole> {
    match field {
        SearchField::From => Some(AddressRole::Sender),
        SearchField::To => Some(AddressRole::Recipient),
        _ => None,
    }
}

pub(super) fn field_name(field: SearchField) -> &'static str {
    match field {
        SearchField::After => "After",
        SearchField::Before => "Before",
        SearchField::From => "From",
        SearchField::Has => "Has",
        SearchField::Is => "Is",
        SearchField::Label => "Label",
        SearchField::Subject => "Subject",
        SearchField::To => "To",
    }
}

/// `typed` is all the text there is, for when it is no operator.
pub(super) fn completions(
    draft: Option<&Draft>,
    typed: &str,
    senders: &[SenderSuggestion],
    dates: &Dates,
    today: Date,
) -> Completions {
    let Some(draft) = draft else {
        return of_fields(&typed.trim().to_lowercase());
    };
    match draft.field {
        SearchField::After | SearchField::Before => of_days(draft, today),
        SearchField::From | SearchField::To => of_people(draft, senders, dates),
        SearchField::Has => of_values(draft, &["attachment"]),
        SearchField::Is => of_values(draft, &STATES),
        SearchField::Subject | SearchField::Label => of_text(draft),
    }
}

fn of_fields(word: &str) -> Completions {
    let starts = |field: &SearchField| field.as_str().starts_with(word);
    let is_field = FIELDS.iter().any(starts);
    let items = FIELDS
        .into_iter()
        .filter(|field| !is_field || starts(field))
        .map(|field| Completion {
            id: format!("field-{}", field.as_str()),
            field,
            label: format!("{}:", field.as_str()),
            detail: Some(example(field).to_owned()),
            count: None,
            does: Completes::Field(field),
        })
        .collect();
    Completions {
        heading: "Filters",
        empty: None,
        items,
    }
}

fn example(field: SearchField) -> &'static str {
    match field {
        SearchField::After | SearchField::Before => "2026-03-01",
        SearchField::From | SearchField::To => "person@example.com",
        SearchField::Has => "attachment",
        SearchField::Is => "starred",
        SearchField::Subject => "invoice",
        SearchField::Label => "",
    }
}

fn of_people(draft: &Draft, senders: &[SenderSuggestion], dates: &Dates) -> Completions {
    let field = draft.field;
    let mut items: Vec<Completion> = senders
        .iter()
        .map(|sender| {
            let name = sender.name.as_deref();
            let is_named =
                name.is_some_and(|name| name.to_lowercase() != sender.address.to_lowercase());
            Completion {
                id: format!("address-{}", sender.address),
                field,
                label: name.unwrap_or(&sender.address).to_owned(),
                detail: is_named.then(|| sender.address.clone()),
                count: Some(dates.locale().number(u64::from(sender.message_count))),
                does: Completes::Filter(SearchFilter {
                    field,
                    value: sender.address.clone(),
                }),
            }
        })
        .collect();
    let typed = draft.value.trim();
    if !typed.is_empty() {
        items.push(Completion {
            id: "as-typed".to_owned(),
            field,
            label: format!("Use “{typed}” as typed"),
            detail: None,
            count: None,
            does: Completes::Filter(SearchFilter {
                field,
                value: typed.to_owned(),
            }),
        });
    }
    let (heading, empty) = if field == SearchField::From {
        ("From user", "No indexed sender answers to that name.")
    } else {
        ("Sent to", "No sent-mail recipient answers to that name.")
    };
    Completions {
        heading,
        empty: Some(empty),
        items,
    }
}

fn of_values(draft: &Draft, values: &[&str]) -> Completions {
    let field = draft.field;
    let typed = draft.value.trim().to_lowercase();
    let items = values
        .iter()
        .filter(|value| value.starts_with(&typed))
        .map(|value| Completion {
            id: format!("value-{value}"),
            field,
            label: format!("{}:{value}", field.as_str()),
            detail: None,
            count: None,
            does: Completes::Filter(SearchFilter {
                field,
                value: (*value).to_owned(),
            }),
        })
        .collect();
    Completions {
        heading: field_name(field),
        empty: Some("No search options match that value."),
        items,
    }
}

/// Days one is likely to mean while nothing is typed, then the day that is.
fn of_days(draft: &Draft, today: Date) -> Completions {
    if !draft.value.trim().is_empty() {
        return Completions {
            empty: Some("Type a day like 2026-03-01, or only a month or a year."),
            ..of_text(draft)
        };
    }
    let field = draft.field;
    let days = if field == SearchField::After {
        [
            ("Last 7 days", today.saturating_sub(7.days())),
            ("Last 30 days", today.saturating_sub(30.days())),
            ("This year", today.first_of_year()),
        ]
    } else {
        [
            ("Today", today),
            ("This month", today.first_of_month()),
            ("This year", today.first_of_year()),
        ]
    };
    let items = days
        .into_iter()
        .map(|(name, day)| Completion {
            id: format!("day-{name}"),
            field,
            label: name.to_owned(),
            detail: Some(day.to_string()),
            count: None,
            does: Completes::Filter(SearchFilter {
                field,
                value: day.to_string(),
            }),
        })
        .collect();
    Completions {
        heading: field_name(field),
        empty: None,
        items,
    }
}

fn of_text(draft: &Draft) -> Completions {
    let item = draft.filter().map(|filter| Completion {
        id: "as-typed".to_owned(),
        field: filter.field,
        label: format!("{}: {}", filter.field.as_str(), filter.value),
        detail: None,
        count: None,
        does: Completes::Filter(filter),
    });
    Completions {
        heading: field_name(draft.field),
        empty: Some("Type a value for this filter."),
        items: item.into_iter().collect(),
    }
}
