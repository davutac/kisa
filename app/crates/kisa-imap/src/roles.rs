//! What each folder is for.
//!
//! A server with `SPECIAL-USE` (RFC 6154) is the authority: a Gmail label that happens to be
//! called "Archive" stays a label. A server without it (iCloud) is read by what folders are
//! usually called. It may send the attributes all the same, as Exchange is reported to. An
//! attribute names the role outright, so it beats a name, and a role an attribute gave one
//! folder is not given to another by its name.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use kisa_mail::ids::MailboxRole;
use kisa_mail::session::ImapMailbox;
use kisa_text::collate::locale_compare;
use kisa_text::whitespace::{is_space, trim};
use unicode_normalization::UnicodeNormalization as _;

use crate::special_use_names::{GENERIC_WORDS, NAMES};

/// RFC 6154's attributes that Kisa reads, in the order they are looked for on one folder.
const ATTRIBUTES: [(&str, MailboxRole); 7] = [
    ("\\All", MailboxRole::All),
    ("\\Archive", MailboxRole::Archive),
    ("\\Drafts", MailboxRole::Drafts),
    ("\\Flagged", MailboxRole::Flagged),
    ("\\Junk", MailboxRole::Junk),
    ("\\Sent", MailboxRole::Sent),
    ("\\Trash", MailboxRole::Trash),
];

/// The order folders with a role are listed in, before all others.
const ORDER: [MailboxRole; 8] = [
    MailboxRole::Inbox,
    MailboxRole::Flagged,
    MailboxRole::Sent,
    MailboxRole::Drafts,
    MailboxRole::All,
    MailboxRole::Archive,
    MailboxRole::Junk,
    MailboxRole::Trash,
];

static ROLES_BY_NAME: LazyLock<HashMap<&str, MailboxRole>> = LazyLock::new(|| {
    NAMES
        .iter()
        .flat_map(|(role, names)| names.iter().map(|name| (*name, *role)))
        .collect()
});

/// A folder as the server listed it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Listed {
    /// Empty when the server has no levels.
    pub delimiter: String,
    pub flags: Vec<String>,
    pub path: String,
}

impl Listed {
    fn has_flag(&self, name: &str) -> bool {
        self.flags
            .iter()
            .any(|flag| flag.eq_ignore_ascii_case(name))
    }

    fn attribute(&self) -> Option<MailboxRole> {
        ATTRIBUTES
            .iter()
            .find(|(name, _)| self.has_flag(name))
            .map(|(_, role)| *role)
    }

    /// The names from the outermost level in.
    fn levels(&self) -> Vec<&str> {
        if self.delimiter.is_empty() {
            vec![&self.path]
        } else {
            self.path.split(&self.delimiter).collect()
        }
    }

    fn is_selectable(&self) -> bool {
        !self.has_flag("\\Noselect") && !self.has_flag("\\NonExistent")
    }
}

/// How much a sign for a role is worth, the best first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Source {
    Attribute,
    Name,
    /// The name is a known one with a word like "mail" or "items" added.
    DecoratedName,
}

/// Gives every folder its role, and puts the folders in order: those with a role first, then by
/// name.
pub(crate) fn to_mailboxes(folders: Vec<Listed>, has_special_use: bool) -> Vec<ImapMailbox> {
    let assigned = assign(&folders, has_special_use);
    let attributes: Vec<Option<MailboxRole>> = folders.iter().map(Listed::attribute).collect();
    let claimed: HashSet<MailboxRole> = attributes.iter().copied().flatten().collect();

    let mut mailboxes: Vec<(Option<MailboxRole>, ImapMailbox)> = folders
        .into_iter()
        .zip(assigned.into_iter().zip(attributes))
        .map(|(folder, (assigned, attribute))| {
            let role = match assigned {
                _ if folder.path.eq_ignore_ascii_case("INBOX") => MailboxRole::Inbox,
                Some((role, Source::Attribute)) => role,
                _ if has_special_use => MailboxRole::None,
                _ if attribute.is_some() => attribute.unwrap_or(MailboxRole::None),
                Some((role, _)) if !claimed.contains(&role) => role,
                _ => MailboxRole::None,
            };
            let selectable = folder.is_selectable();
            let mailbox = ImapMailbox {
                delimiter: folder.delimiter,
                flags: folder.flags,
                path: folder.path,
                role,
                selectable,
            };

            (assigned.map(|(role, _)| role), mailbox)
        })
        .collect();

    mailboxes.sort_by(|(left_role, left), (right_role, right)| {
        let place = |role: &Option<MailboxRole>| {
            ORDER
                .iter()
                .position(|known| Some(*known) == *role)
                .unwrap_or(ORDER.len())
        };

        place(left_role)
            .cmp(&place(right_role))
            .then_with(|| compare_paths(left, right))
    });
    mailboxes.into_iter().map(|(_, mailbox)| mailbox).collect()
}

/// Gives each role to one folder, and each folder one role. Of several that could have a role,
/// the one with the best sign gets it, then the one fewest levels down, then the first by name.
fn assign(folders: &[Listed], reads_attributes: bool) -> Vec<Option<(MailboxRole, Source)>> {
    let mut candidates: Vec<(Source, usize, usize, MailboxRole)> = Vec::new();

    for (index, folder) in folders.iter().enumerate() {
        let depth = folder.levels().len();
        let exists = !folder.has_flag("\\NonExistent");

        if folder.path.eq_ignore_ascii_case("INBOX") && exists {
            candidates.push((Source::Name, depth, index, MailboxRole::Inbox));
        }

        let attribute = folder.attribute().filter(|_| reads_attributes);
        let sign = match attribute {
            Some(role) => Some((role, Source::Attribute)),
            None => role_by_name(folder.levels().last().unwrap_or(&"")).filter(|_| exists),
        };

        if let Some((role, source)) = sign {
            candidates.push((source, depth, index, role));
        }
    }

    candidates.sort_by(|left, right| {
        (left.0, left.1)
            .cmp(&(right.0, right.1))
            .then_with(|| locale_compare(&folders[left.2].path, &folders[right.2].path))
    });

    let mut assigned: Vec<Option<(MailboxRole, Source)>> = vec![None; folders.len()];
    let mut taken = HashSet::new();

    for (source, _, index, role) in candidates {
        if assigned[index].is_none() && taken.insert(role) {
            assigned[index] = Some((role, source));
        }
    }

    assigned
}

fn role_by_name(name: &str) -> Option<(MailboxRole, Source)> {
    let name = fold(name);

    if let Some(role) = ROLES_BY_NAME.get(name.as_str()) {
        return Some((*role, Source::Name));
    }

    // "Sent Mail" is the Sent folder, "Sent to clients" is not: exactly one word may be left.
    let is_separator = |character: char| {
        is_space(character)
            || matches!(
                character,
                '-' | '_' | '/' | '.' | ',' | '(' | ')' | '[' | ']'
            )
    };
    let mut words = name
        .split(is_separator)
        .filter(|word| !word.is_empty() && !GENERIC_WORDS.contains(word));
    let core = words.next().filter(|_| words.next().is_none())?;

    ROLES_BY_NAME
        .get(core)
        .map(|role| (*role, Source::DecoratedName))
}

/// The form the table is in. The marks removed are for writing direction; programs put them into
/// names for display.
fn fold(name: &str) -> String {
    let lower: String = name
        .to_lowercase()
        .chars()
        .filter(|character| !matches!(character, '\u{200E}' | '\u{200F}'))
        .collect();

    trim(&lower).nfkc().collect()
}

/// Level by level, so that a folder's subfolders follow it. Names the reader's language does not
/// tell apart are ordered by their characters: sorting needs an order without contradictions,
/// whatever names a server lists.
fn compare_paths(left: &ImapMailbox, right: &ImapMailbox) -> Ordering {
    fn levels(mailbox: &ImapMailbox) -> impl Iterator<Item = &str> {
        let delimiter = Some(mailbox.delimiter.as_str()).filter(|delimiter| !delimiter.is_empty());
        let mut rest = Some(mailbox.path.as_str());

        std::iter::from_fn(move || {
            let path = rest?;
            let (level, after) = match delimiter.and_then(|delimiter| path.split_once(delimiter)) {
                Some((level, after)) => (level, Some(after)),
                None => (path, None),
            };
            rest = after;
            Some(level)
        })
    }

    let mut lefts = levels(left);
    let mut rights = levels(right);

    loop {
        let (level, other) = match (lefts.next(), rights.next()) {
            (None, None) => return left.path.cmp(&right.path),
            (level, other) => (level.unwrap_or_default(), other.unwrap_or_default()),
        };
        let order = locale_compare(level, other);

        if order.is_ne() {
            return order;
        }
    }
}
