//! How recipient completion matches what was typed against known addresses.
//!
//! The engine narrows the cached correspondents with it and the composer merges those with the
//! conversation's own addresses, so both must rank alike.
//!
//! Matches fall into tiers rather than a continuous score, so that within a tier the caller's
//! order, most-mailed first, decides. Case folds without the user's locale, which would turn a
//! Turkish `I` into `ı`.

use std::cmp::Reverse;
use std::collections::HashSet;

use crate::whitespace::trim;

/// Weakest first.
#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
enum Tier {
    InOrder,
    Contains,
    WordStart,
    Prefix,
    Exact,
}

#[derive(Clone, Copy, Debug)]
pub struct AddressCandidate<'a> {
    pub address: &'a str,
    pub name: Option<&'a str>,
}

/// Lowercases a draft for [`is_address_match`] and [`rank_address_matches`].
pub fn to_address_query(draft: &str) -> String {
    trim(draft).to_lowercase()
}

pub fn is_address_match(query: &str, candidate: AddressCandidate<'_>) -> bool {
    match_address(query, candidate).is_some()
}

/// The candidates that match, best tier first, keeping their order within one.
pub fn rank_address_matches<T>(
    query: &str,
    candidates: impl IntoIterator<Item = T>,
    describe: impl Fn(&T) -> AddressCandidate<'_>,
) -> Vec<T> {
    let mut matches: Vec<(Tier, T)> = candidates
        .into_iter()
        .filter_map(|candidate| {
            let tier = match_address(query, describe(&candidate))?;

            Some((tier, candidate))
        })
        .collect();
    matches.sort_by_key(|(tier, _)| Reverse(*tier));

    matches
        .into_iter()
        .map(|(_, candidate)| candidate)
        .collect()
}

/// Completions for a recipient being typed, ranked as the engine ranks correspondents, so the
/// conversation's own addresses and indexed ones interleave by how well they match.
///
/// A draft with space around it is being finished, not completed, so it gets none.
pub fn find_address_suggestions<T>(
    draft: &str,
    candidates: impl IntoIterator<Item = T>,
    excluded: &[&str],
    limit: usize,
    describe: impl Fn(&T) -> AddressCandidate<'_>,
) -> Vec<T> {
    if draft.is_empty() || trim(draft) != draft {
        return Vec::new();
    }

    let mut seen: HashSet<String> = excluded.iter().map(|a| a.to_lowercase()).collect();
    let unique = candidates
        .into_iter()
        .filter(|candidate| seen.insert(describe(candidate).address.to_lowercase()));
    let mut suggestions = rank_address_matches(&to_address_query(draft), unique, &describe);
    suggestions.truncate(limit);

    suggestions
}

/// How well an address, or its owner's name, matches a query from [`to_address_query`]. Only an
/// address can match exactly, so typing a full address puts it ahead of a person merely named that
/// way.
fn match_address(query: &str, candidate: AddressCandidate<'_>) -> Option<Tier> {
    if query.is_empty() {
        return None;
    }

    let by_address = match_text(&candidate.address.to_lowercase(), query);
    let by_name = candidate
        .name
        .and_then(|name| match_text(&name.to_lowercase(), query))
        .map(|tier| tier.min(Tier::Prefix));

    by_address.max(by_name)
}

fn match_text(text: &str, needle: &str) -> Option<Tier> {
    if text == needle {
        return Some(Tier::Exact);
    }

    if text.starts_with(needle) {
        return Some(Tier::Prefix);
    }

    let starts_word = text
        .match_indices([' ', '-', '.', '@', '_', '+'])
        .any(|(index, _)| text[index + 1..].starts_with(needle));

    if starts_word {
        return Some(Tier::WordStart);
    }

    if text.contains(needle) {
        return Some(Tier::Contains);
    }

    let mut rest = text.chars();

    needle
        .chars()
        .all(|letter| rest.any(|character| character == letter))
        .then_some(Tier::InOrder)
}
