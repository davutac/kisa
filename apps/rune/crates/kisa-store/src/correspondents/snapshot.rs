//! One account's known addresses.

use std::cmp::Ordering;
use std::collections::HashMap;

use kisa_contracts::SenderSuggestion;
use kisa_mail::store::MailAddress;
use kisa_text::address_match::AddressCandidate;
use kisa_text::collate::locale_compare;
use kisa_text::whitespace::trim;

use super::MAX_CORRESPONDENTS_PER_ACCOUNT;

/// People by address, whatever its case, in the order they were added. That order decides between
/// two that compare equal.
#[derive(Default)]
pub(super) struct Snapshot {
    people: Vec<(String, SenderSuggestion)>,
    positions: HashMap<String, usize>,
}

impl Snapshot {
    /// Takes people as they were counted. The last of two with one address stays.
    pub(super) fn new(people: impl IntoIterator<Item = SenderSuggestion>) -> Self {
        let mut snapshot = Self::default();

        for person in people {
            let key = to_key(&person.address);

            match snapshot.positions.get(&key) {
                Some(position) => snapshot.people[*position].1 = person,
                None => snapshot.push(key, person),
            }
        }

        snapshot
    }

    pub(super) fn entries(&self) -> impl Iterator<Item = (&str, &SenderSuggestion)> {
        self.people.iter().map(|(key, person)| (&**key, person))
    }

    /// Adds addresses it does not know, and names to those it knows without one. It does not
    /// count further mail from someone known, so it may be told of the same message twice.
    pub(super) fn remember(&mut self, seen: Vec<MailAddress>) {
        for mailbox in seen {
            let key = to_key(&mailbox.address);

            if key.is_empty() {
                continue;
            }

            match self.positions.get(&key) {
                Some(position) => {
                    let known = &mut self.people[*position].1;

                    if known.name.is_none() {
                        known.name = mailbox.name;
                    }
                }
                None => self.push(
                    key,
                    SenderSuggestion {
                        address: mailbox.address,
                        message_count: 1,
                        name: mailbox.name,
                    },
                ),
            }
        }

        if self.people.len() > MAX_CORRESPONDENTS_PER_ACCOUNT {
            self.keep_most_mailed();
        }
    }

    fn push(&mut self, key: String, person: SenderSuggestion) {
        self.positions.insert(key.clone(), self.people.len());
        self.people.push((key, person));
    }

    fn keep_most_mailed(&mut self) {
        self.people
            .sort_by(|(_, left), (_, right)| compare(left, right));
        self.people.truncate(MAX_CORRESPONDENTS_PER_ACCOUNT);
        self.positions = self
            .people
            .iter()
            .enumerate()
            .map(|(position, (key, _))| (key.clone(), position))
            .collect();
    }
}

fn to_key(address: &str) -> String {
    trim(address).to_lowercase()
}

/// Most mail first, then by address.
pub(super) fn compare(left: &SenderSuggestion, right: &SenderSuggestion) -> Ordering {
    right
        .message_count
        .cmp(&left.message_count)
        .then_with(|| locale_compare(&left.address, &right.address))
}

pub(super) fn describe(person: &SenderSuggestion) -> AddressCandidate<'_> {
    AddressCandidate {
        address: &person.address,
        name: person.name.as_deref(),
    }
}
