use kisa_contracts::Template;
use kisa_text::collate::{Collation, CollationOptions, Sensitivity};
use kisa_text::whitespace;

use crate::dates::Locale;

pub const MAX_TEMPLATE_SUGGESTIONS: usize = 8;

/// The templates the composer's `/` menu offers for what was typed after the slash: those whose
/// name contains it, names starting with it first, then by name. Templates keep their order where
/// names are equal but for case and accents.
pub fn template_suggestions<'a>(
    templates: &'a [Template],
    query: &str,
    locale: Locale,
) -> Vec<&'a Template> {
    let query = to_lowercase(whitespace::trim(query), locale);
    let names = Collation::new(
        locale.tag(),
        CollationOptions {
            sensitivity: Sensitivity::Base,
            numeric: false,
        },
    );
    let mut found: Vec<(bool, &Template)> = templates
        .iter()
        .filter_map(|template| {
            let name = to_lowercase(&template.input.name, locale);

            name.contains(&query)
                .then(|| (!name.starts_with(&query), template))
        })
        .collect();

    found.sort_by(|(left_rank, left), (right_rank, right)| {
        left_rank
            .cmp(right_rank)
            .then_with(|| names.compare(&left.input.name, &right.input.name))
    });
    found.truncate(MAX_TEMPLATE_SUGGESTIONS);

    found.into_iter().map(|(_, template)| template).collect()
}

/// `toLocaleLowerCase`: Turkish pairs `I` with `ı` and `İ` with `i`.
fn to_lowercase(text: &str, locale: Locale) -> String {
    if locale.tag() == "tr" {
        text.replace('I', "ı").replace('İ', "i").to_lowercase()
    } else {
        text.to_lowercase()
    }
}
