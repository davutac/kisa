//! Checking the filters a model gives for a list of mail.

use jiff::civil::Date;
use kisa_contracts::{AiSearch, Reply, SearchField, SearchFilter};
use kisa_text::whitespace;

use crate::generation::ListFilters;

const NOT_UNDERSTOOD: &str = "The AI model found nothing to search for in this. Try other words";
const INVALID: &str = "The AI model returned an invalid search. Try again";

/// A day that is wrong refuses the whole answer: without it the search would find other mail than was
/// asked for, and look as if it had worked.
pub(crate) fn to_search(answer: &ListFilters) -> Reply<AiSearch> {
    let (after, before) = (day(&answer.after)?, day(&answer.before)?);
    if let (Some(after), Some(before)) = (after, before)
        && after >= before
    {
        return Err(INVALID.into());
    }

    let values = [
        (SearchField::From, plain(&answer.from)),
        (SearchField::To, plain(&answer.to)),
        (SearchField::Subject, plain(&answer.subject)),
        (SearchField::After, written(after)),
        (SearchField::Before, written(before)),
        (
            SearchField::Has,
            chosen(answer.has_attachment, "attachment"),
        ),
        (SearchField::Is, chosen(answer.is_starred, "starred")),
    ];
    let search = AiSearch {
        filters: values
            .into_iter()
            .filter(|(_, value)| !value.is_empty())
            .map(|(field, value)| SearchFilter { field, value })
            .collect(),
        text: plain(&answer.text),
    };

    if search.filters.is_empty() && search.text.is_empty() {
        return Err(NOT_UNDERSTOOD.into());
    }
    search.validate().map_err(|_| INVALID)?;
    Ok(search)
}

fn day(value: &str) -> Reply<Option<Date>> {
    match whitespace::trim(value) {
        "" => Ok(None),
        value => value.parse().map(Some).map_err(|_| INVALID.into()),
    }
}

fn written(day: Option<Date>) -> String {
    day.map(|day| day.to_string()).unwrap_or_default()
}

fn chosen(is_chosen: bool, value: &str) -> String {
    if is_chosen { value } else { "" }.to_owned()
}

/// On one line and without quotes, which mean something in the search bar.
fn plain(value: &str) -> String {
    let words: Vec<&str> = value
        .split(|letter: char| letter.is_whitespace() || letter == '"')
        .filter(|word| !word.is_empty())
        .collect();
    words.join(" ")
}
