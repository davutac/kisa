//! Where an account's own mailboxes are (RFC 2342).
//!
//! Some servers (Courier, older Cyrus) keep them below a prefix such as `INBOX.` and refuse to
//! create one outside it, so a path without the prefix gets it.

use std::borrow::Cow;

use crate::wire::Token;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Namespace {
    prefix: String,
    /// Where other people's and shared mailboxes are. A path there is whole as it is.
    foreign: Vec<String>,
}

impl Namespace {
    /// Reads `((prefix delimiter) …) ((…)) ((…))`: the user's own, other users', shared.
    pub fn read(values: &[Token<'_>]) -> Self {
        let prefixes = |index: usize| -> Vec<String> {
            let entries = values.get(index).and_then(Token::list).unwrap_or_default();
            entries.iter().filter_map(read_prefix).collect()
        };
        let foreign = prefixes(1).into_iter().chain(prefixes(2));

        Self {
            prefix: prefixes(0).into_iter().next().unwrap_or_default(),
            foreign: foreign.filter(|prefix| !prefix.is_empty()).collect(),
        }
    }

    /// The path as the server knows it. `INBOX` is the same mailbox in any case.
    pub fn resolve<'p>(&self, path: &'p str) -> Cow<'p, str> {
        if path.eq_ignore_ascii_case("INBOX") {
            return Cow::Borrowed("INBOX");
        }

        let is_whole = path.starts_with(&self.prefix)
            || self.foreign.iter().any(|prefix| path.starts_with(prefix));

        if is_whole {
            Cow::Borrowed(path)
        } else {
            Cow::Owned(format!("{}{path}", self.prefix))
        }
    }
}

fn read_prefix(entry: &Token<'_>) -> Option<String> {
    let fields = entry.list()?;
    let mut prefix = fields.first()?.text()?.into_owned();
    let delimiter = fields.get(1)?.text().unwrap_or_default();

    if !prefix.is_empty() && !prefix.ends_with(&*delimiter) {
        prefix.push_str(&delimiter);
    }

    Some(prefix)
}
