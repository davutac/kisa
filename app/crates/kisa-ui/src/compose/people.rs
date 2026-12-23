//! To, Cc and Bcc: the addresses, the one being typed, and who it could be.
//!
//! Nothing typed is dropped in silence. Text that is not an address stays in its field, marked, and
//! holds the message back until it is mended or cleared.

use super::letter::{Letter, Place, letter, letter_mut, sender};
use crate::ui::Ui;
use kisa_contracts::{AddressRole, SenderSuggestion, SenderSuggestionRequest};
use kisa_kit::ui::combobox::ComboboxState;
use kisa_kit::ui::input::put_text;
use kisa_text::address::{
    AddressHeaders, merge_unique_email_addresses, parse_email_address_list, thread_email_addresses,
};
use kisa_text::address_match::{AddressCandidate, find_address_suggestions};
use kisa_text::whitespace::trim;
use rune::Tx;

/// How many the list shows.
const SUGGESTIONS: usize = 8;
/// How many are asked for: some fall out because they are in the field already.
const CANDIDATES: u32 = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Field {
    To,
    Cc,
    Bcc,
}

impl Field {
    pub const ALL: [Self; 3] = [Self::To, Self::Cc, Self::Bcc];

    pub fn label(self) -> &'static str {
        match self {
            Self::To => "To",
            Self::Cc => "Cc",
            Self::Bcc => "Bcc",
        }
    }

    pub fn key(self, place: Place) -> String {
        place.key(match self {
            Self::To => "to",
            Self::Cc => "cc",
            Self::Bcc => "bcc",
        })
    }
}

#[derive(Default)]
pub(crate) struct Recipients {
    pub addresses: Vec<String>,
    /// The text being typed and the open list.
    pub typing: ComboboxState,
    /// The text cannot be read as addresses.
    pub is_invalid: bool,
    /// Cc and Bcc show once they were asked for or used.
    pub is_shown: bool,
    /// The engine's last answer. It stays until the next one, so that the list does not blink.
    found: Vec<SenderSuggestion>,
    searches: u64,
}

impl Recipients {
    pub fn of(addresses: Vec<String>) -> Self {
        Self {
            is_shown: !addresses.is_empty(),
            addresses,
            ..Self::default()
        }
    }

    pub fn is_visible(&self) -> bool {
        self.is_shown || !self.addresses.is_empty()
    }

    fn typed(&self) -> &str {
        &self.typing.query.text
    }

    fn add<'a>(&mut self, added: impl IntoIterator<Item = &'a str>) {
        let current: Vec<&str> = self.addresses.iter().map(String::as_str).collect();
        let added: Vec<&str> = added.into_iter().collect();
        let merged: Vec<String> = merge_unique_email_addresses(&current, added)
            .into_iter()
            .map(str::to_owned)
            .collect();
        self.addresses = merged;
        self.clear();
    }

    /// Takes the typed text out.
    pub fn clear(&mut self) {
        self.typing.clear();
        self.is_invalid = false;
    }

    /// Makes addresses of what was typed. It answers false, and marks the text, if any of it is none.
    pub fn commit(&mut self) -> bool {
        let typed = self.typed().to_owned();
        if trim(&typed).is_empty() {
            return true;
        }
        let addresses = parse_email_address_list(&typed);
        if addresses.is_empty() {
            self.is_invalid = true;
            return false;
        }
        self.add(addresses);
        true
    }

    /// Whether [`commit`](Self::commit) would leave nothing behind.
    pub fn is_complete(&self) -> bool {
        trim(self.typed()).is_empty() || !parse_email_address_list(self.typed()).is_empty()
    }

    /// Whether this field gives a message at least one address to go to.
    pub fn has_someone(&self) -> bool {
        !self.addresses.is_empty() || !parse_email_address_list(self.typed()).is_empty()
    }
}

/// A suggestion matches loosely, so "ann@corp.com" may light "joann@corp.com". Once the text is a
/// whole address with a domain, Enter and Tab keep it, unless the lit one merely completes it.
fn keeps_typed_address(typed: &str, lit: &str) -> bool {
    let is_address = parse_email_address_list(typed) == [typed]
        && typed
            .split_once('@')
            .is_some_and(|(_, domain)| domain.contains('.'));
    is_address && !lit.to_lowercase().starts_with(&typed.to_lowercase())
}

pub(crate) fn recipients_mut(letter: &mut Letter, field: Field) -> &mut Recipients {
    match field {
        Field::To => &mut letter.to,
        Field::Cc => &mut letter.cc,
        Field::Bcc => &mut letter.bcc,
    }
}

pub(crate) fn recipients(letter: &Letter, field: Field) -> &Recipients {
    match field {
        Field::To => &letter.to,
        Field::Cc => &letter.cc,
        Field::Bcc => &letter.bcc,
    }
}

/// Who the typed text could be: the conversation's people, and whom the account writes with.
pub(crate) fn suggestions(ui: &Ui, place: Place, field: Field) -> Vec<SenderSuggestion> {
    let Some(letter) = letter(ui, place) else {
        return Vec::new();
    };
    let own = recipients(letter, field);
    if own.typed().is_empty() {
        return Vec::new();
    }
    let account_id = sender(ui, place);
    let mut excluded: Vec<&str> = account_id.iter().map(|id| id.as_str()).collect();
    excluded.extend(own.addresses.iter().map(String::as_str));

    let mut candidates = participants(ui, place);
    if account_id.is_some() {
        candidates.extend(own.found.iter().cloned());
    }
    find_address_suggestions(own.typed(), candidates, &excluded, SUGGESTIONS, |one| {
        AddressCandidate {
            address: &one.address,
            name: one.name.as_deref(),
        }
    })
}

fn participants(ui: &Ui, place: Place) -> Vec<SenderSuggestion> {
    let Place::Reply(win) = place else {
        return Vec::new();
    };
    let Some(thread) = ui.reader(win).and_then(|reader| reader.thread()) else {
        return Vec::new();
    };
    let headers: Vec<AddressHeaders<'_>> = thread.messages.iter().map(headers_of).collect();
    thread_email_addresses(&headers, &[thread.account_id.as_str()])
        .into_iter()
        .map(|address| SenderSuggestion {
            address: address.to_owned(),
            message_count: 0,
            name: None,
        })
        .collect()
}

pub(crate) fn headers_of(message: &kisa_contracts::ThreadMessage) -> AddressHeaders<'_> {
    AddressHeaders {
        from: &message.from,
        reply_to: message.reply_to.as_deref(),
        to: message.to.as_deref(),
        cc: message.cc.as_deref(),
        bcc: message.bcc.as_deref(),
    }
}

/// The user typed in a field.
pub(crate) fn typed(ui: &mut Ui, place: Place, field: Field) {
    let account_id = sender(ui, place).cloned();
    let letter = letter_mut(ui, place);
    let stamp = letter.stamp();
    let own = recipients_mut(letter, field);
    own.is_invalid = false;
    own.is_shown = true;
    own.searches += 1;
    let (search, typed) = (own.searches, own.typed().to_owned());
    let Some(account_id) = account_id.filter(|_| !typed.is_empty()) else {
        return;
    };
    let request = SenderSuggestionRequest {
        account_ids: vec![account_id],
        limit: Some(CANDIDATES),
        query: Some(typed),
        role: Some(AddressRole::Correspondent),
    };
    ui.ask(
        place.win(),
        |service, done| service.list_senders(request, done),
        move |ui, reply, _| {
            if let Some(letter) = super::letter::letter_for(ui, place, stamp) {
                let own = recipients_mut(letter, field);
                if own.searches == search {
                    own.found = reply.unwrap_or_default();
                }
            }
        },
    );
}

/// What Tab takes: the lit suggestion, unless the text is an address of its own.
pub(crate) fn hinted(own: &Recipients, suggestions: &[SenderSuggestion]) -> Option<String> {
    own.typing
        .lit(suggestions.iter().map(|one| one.address.as_str()))
        .filter(|lit| !keeps_typed_address(own.typed(), lit))
}

pub(crate) fn choose(ui: &mut Ui, place: Place, field: Field, address: &str, tx: &mut Tx) {
    let own = recipients_mut(letter_mut(ui, place), field);
    let addresses = parse_email_address_list(address);
    if addresses.is_empty() {
        own.is_invalid = true;
        return;
    }
    own.add(addresses);
    changed(ui, place, tx);
}

pub(crate) fn remove(ui: &mut Ui, place: Place, field: Field, address: &str, tx: &mut Tx) {
    let own = recipients_mut(letter_mut(ui, place), field);
    own.is_shown = true;
    own.addresses.retain(|one| one != address);
    changed(ui, place, tx);
}

/// Enter, a comma, a semicolon, a space, or leaving the field.
pub(crate) fn commit(ui: &mut Ui, place: Place, field: Field, tx: &mut Tx) {
    recipients_mut(letter_mut(ui, place), field).commit();
    changed(ui, place, tx);
}

/// Before the message goes or is put away: takes what is still being typed, the lit suggestion where
/// Tab would take it. It answers false if something is left that is no address.
pub(crate) fn commit_all(ui: &mut Ui, place: Place, takes_hint: bool, tx: &mut Tx) -> bool {
    let mut all_done = true;
    for field in Field::ALL {
        let suggestions = suggestions(ui, place, field);
        let own = recipients_mut(letter_mut(ui, place), field);
        if takes_hint && let Some(address) = hinted(own, &suggestions) {
            own.add([address.as_str()]);
        }
        all_done &= own.commit();
    }
    changed(ui, place, tx);
    all_done
}

/// Whether [`commit_all`] would leave no text behind, the lit suggestion taken.
pub(crate) fn can_commit_all(ui: &Ui, place: Place) -> bool {
    letter(ui, place).is_some_and(|letter| {
        Field::ALL.into_iter().all(|field| {
            let own = recipients(letter, field);
            own.is_complete() || hinted(own, &suggestions(ui, place, field)).is_some()
        })
    })
}

/// Whether a message has someone to go to once [`commit_all`] has run.
pub(crate) fn will_have_someone(ui: &Ui, place: Place) -> bool {
    letter(ui, place).is_some_and(|letter| {
        letter.to.has_someone() || hinted(&letter.to, &suggestions(ui, place, Field::To)).is_some()
    })
}

/// Puts other addresses into the fields, as a template does.
pub(crate) fn replace(letter: &mut Letter, to: Vec<String>, cc: Vec<String>, bcc: Vec<String>) {
    letter.to = Recipients::of(to);
    letter.cc = Recipients::of(cc);
    letter.bcc = Recipients::of(bcc);
}

/// The Cc and Bcc buttons: shows the field and goes there, or hides it while it is empty.
pub(crate) fn toggle(ui: &mut Ui, place: Place, field: Field, tx: &mut Tx) {
    let own = recipients_mut(letter_mut(ui, place), field);
    let is_blank = own.addresses.is_empty() && trim(own.typed()).is_empty();
    if own.is_shown && is_blank {
        own.is_shown = false;
        put_text(&mut own.typing.query, "");
        return;
    }
    focus(ui, place, field, tx);
}

pub(crate) fn focus(ui: &mut Ui, place: Place, field: Field, tx: &mut Tx) {
    recipients_mut(letter_mut(ui, place), field).is_shown = true;
    tx.focus(field.key(place), true);
}

fn changed(ui: &mut Ui, place: Place, tx: &mut Tx) {
    if let Place::Reply(win) = place {
        crate::reply::changed(ui, win, tx);
    }
}
