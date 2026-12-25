//! Turning a search in plain words into the filters of the search bar.
//!
//! The model sees the words and today's date, and no mail, address or label. Names stay as they were
//! written: the index finds a person by name.

use jiff::civil::Date;
use kisa_contracts::{AiSearch, AiSearchRequest, Reply, SearchField, SearchFilter};
use kisa_text::whitespace;

use crate::generation::{SearchAnswer, choose_model, generate};
use crate::host::AiHost;
use crate::prompts::{SEARCH_SYSTEM, search_prompt};
use crate::providers::Providers;
use crate::writing::runtime_context;

const NOT_UNDERSTOOD: &str = "The AI model found nothing to search for in this. Try other words";
const INVALID: &str = "The AI model returned an invalid search. Try again";

pub(crate) async fn read_search(
    host: &dyn AiHost,
    providers: &Providers,
    request: AiSearchRequest,
) -> Reply<AiSearch> {
    let settings = host.settings().await?;
    let model = choose_model(&settings, request.model)?;
    let prompt = search_prompt(whitespace::trim(&request.words), &runtime_context());

    let answer: SearchAnswer = generate(providers, &model, SEARCH_SYSTEM, &prompt).await?;
    to_search(&answer)
}

/// A day that is wrong refuses the whole answer: without it the search would find other mail than was
/// asked for, and look as if it had worked.
fn to_search(answer: &SearchAnswer) -> Reply<AiSearch> {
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
