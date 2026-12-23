//! Addresses to suggest: who wrote, whom the user wrote to, or both.

use kisa_contracts::{AccountId, AddressRole, SenderSuggestion, SenderSuggestionRequest};
use kisa_mail::ids::SystemLabel;
use kisa_mail::listing::Labelled;
use kisa_text::address_match::{
    AddressCandidate, is_address_match, rank_address_matches, to_address_query,
};
use kisa_text::collate::locale_compare;
use kisa_text::whitespace::trim;

use super::FakeWorld;
use super::mail::Message;
use super::search::contains;

const DEFAULT_LIMIT: u32 = 8;
const MAX_LIMIT: u32 = 50;

fn describe(suggestion: &SenderSuggestion) -> AddressCandidate<'_> {
    AddressCandidate {
        address: &suggestion.address,
        name: suggestion.name.as_deref(),
    }
}

/// Counts an address, ignoring case, and keeps the last name in alphabetical order, as the
/// database's grouping does.
fn count(suggestions: &mut Vec<SenderSuggestion>, address: &str, name: Option<&str>) {
    let known = suggestions
        .iter_mut()
        .find(|known| known.address.eq_ignore_ascii_case(address));

    if let Some(known) = known {
        known.message_count += 1;

        if name > known.name.as_deref() {
            known.name = name.map(str::to_owned);
        }
    } else {
        suggestions.push(SenderSuggestion {
            address: address.to_owned(),
            message_count: 1,
            name: name.map(str::to_owned),
        });
    }
}

impl FakeWorld {
    pub fn suggest_senders(&self, request: &SenderSuggestionRequest) -> Vec<SenderSuggestion> {
        let limit = request
            .limit
            .unwrap_or(DEFAULT_LIMIT)
            .clamp(1, MAX_LIMIT)
            .try_into()
            .unwrap_or(usize::MAX);
        let query = request.query.as_deref().unwrap_or_default();
        let mut found = match request.role {
            Some(AddressRole::Correspondent) => {
                self.correspondents(&request.account_ids, &to_address_query(query))
            }
            Some(AddressRole::Recipient) => self.recipients(&request.account_ids, trim(query)),
            Some(AddressRole::Sender) | None => self.writers(&request.account_ids, trim(query)),
        };
        found.truncate(limit);
        found
    }

    fn mail_of(&self, accounts: &[AccountId]) -> impl Iterator<Item = &Message> {
        self.messages
            .iter()
            .filter(move |message| accounts.contains(&message.account_id))
    }

    fn writers(&self, accounts: &[AccountId], query: &str) -> Vec<SenderSuggestion> {
        let mut found = Vec::new();

        for message in self.mail_of(accounts) {
            let from = &message.from;
            let matches = contains(&from.address, query)
                || from
                    .name
                    .as_deref()
                    .is_some_and(|name| contains(name, query));

            if matches {
                count(&mut found, &from.address, from.name.as_deref());
            }
        }

        by_count(found)
    }

    /// Whom these accounts wrote to.
    fn recipients(&self, accounts: &[AccountId], query: &str) -> Vec<SenderSuggestion> {
        let mut found = Vec::new();

        for message in self.mail_of(accounts) {
            if accounts
                .iter()
                .any(|account| *account == message.from.address.as_str())
            {
                for address in message.to.iter().filter(|address| contains(address, query)) {
                    count(&mut found, address, None);
                }
            }
        }

        by_count(found)
    }

    /// Everyone in the accounts' mail outside Spam. A query ranks how well they match first.
    fn correspondents(&self, accounts: &[AccountId], query: &str) -> Vec<SenderSuggestion> {
        let mut found = Vec::new();
        let is_kept = |message: &&Message| {
            !message
                .copies
                .iter()
                .any(|copy| copy.is_in(SystemLabel::Spam))
        };

        for message in self.mail_of(accounts).filter(is_kept) {
            count(
                &mut found,
                &message.from.address,
                message.from.name.as_deref(),
            );

            for address in message.to.iter().chain(&message.cc).chain(&message.bcc) {
                count(&mut found, address, None);
            }
        }

        found.sort_by(|left, right| {
            right
                .message_count
                .cmp(&left.message_count)
                .then_with(|| locale_compare(&left.address, &right.address))
        });

        if query.is_empty() {
            return found;
        }

        found.retain(|suggestion| is_address_match(query, describe(suggestion)));
        rank_address_matches(query, found, describe)
    }
}

fn by_count(mut found: Vec<SenderSuggestion>) -> Vec<SenderSuggestion> {
    found.sort_by(|left, right| {
        right
            .message_count
            .cmp(&left.message_count)
            .then_with(|| left.address.cmp(&right.address))
    });
    found
}
