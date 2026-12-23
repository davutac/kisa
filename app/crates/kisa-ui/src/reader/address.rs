//! The mailboxes in a message's headers, as the reader writes them. A header is what the sender
//! wrote, so everything here is text to show, never something to trust.

pub use kisa_text::address::extract_email_addresses;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mailbox<'a> {
    /// The whole header when there is no address in it.
    pub email: &'a str,
    pub name: Option<&'a str>,
}

impl<'a> Mailbox<'a> {
    pub fn label(self) -> &'a str {
        self.name.unwrap_or(self.email)
    }
}

/// The first mailbox of a header. More forgiving than `kisa_text::address::parse_mailbox`: whatever a
/// message claims to be from has to be shown.
pub fn parse(header: &str) -> Mailbox<'_> {
    let Some(email) = extract_email_addresses(header).next() else {
        return Mailbox {
            email: header,
            name: None,
        };
    };
    let name = header.find('<').map_or("", |at| header[..at].trim());
    let name = name.strip_prefix('"').unwrap_or(name);
    let name = name.strip_suffix('"').unwrap_or(name).trim();
    Mailbox {
        email,
        name: (!name.is_empty()).then_some(name),
    }
}

/// Every address of a header, or the header as it is when it holds none.
pub fn listed(header: &str) -> Vec<&str> {
    let emails: Vec<_> = extract_email_addresses(header).collect();
    if emails.is_empty() {
        vec![header]
    } else {
        emails
    }
}
