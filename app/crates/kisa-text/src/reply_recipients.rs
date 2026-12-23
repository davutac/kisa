//! Who a reply goes to.

use crate::address::{AddressHeaders, extract_email_addresses, unique_addresses};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MessageAction {
    Forward,
    Reply,
    ReplyAll,
}

/// There is no Bcc: a reply never copies one from the message it answers.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ReplyRecipients<'a> {
    pub to: Vec<&'a str>,
    pub cc: Vec<&'a str>,
}

pub fn initial_reply_recipients<'a>(
    account_address: &str,
    action: MessageAction,
    message: &AddressHeaders<'a>,
) -> ReplyRecipients<'a> {
    if action == MessageAction::Forward {
        return ReplyRecipients::default();
    }

    let senders = addresses_in(Some(message.reply_to.unwrap_or(message.from)));
    let original_to = addresses_in(message.to);
    let mut to = unique_addresses(senders, [account_address]);

    // The account wrote this message, so a reply continues to the people it was sent to.
    if to.is_empty() {
        to = unique_addresses(original_to.iter().copied(), [account_address]);
    }

    if action == MessageAction::Reply {
        return ReplyRecipients { to, cc: Vec::new() };
    }

    let others = unique_addresses(original_to, except(account_address, &to));
    to.extend(others);
    let cc = unique_addresses(addresses_in(message.cc), except(account_address, &to));

    ReplyRecipients { to, cc }
}

/// Whether replying to everyone would reach more than one person.
pub fn should_show_reply_all(account_address: &str, message: &AddressHeaders<'_>) -> bool {
    let recipients = initial_reply_recipients(account_address, MessageAction::ReplyAll, message);

    recipients.to.len() + recipients.cc.len() > 1
}

fn except<'a>(account_address: &'a str, to: &[&'a str]) -> Vec<&'a str> {
    std::iter::once(account_address)
        .chain(to.iter().copied())
        .collect()
}

/// A header without a readable address is kept whole, so the composer shows it rather than quietly
/// dropping a recipient.
fn addresses_in(header: Option<&str>) -> Vec<&str> {
    let Some(header) = header else {
        return Vec::new();
    };

    let addresses: Vec<&str> = extract_email_addresses(header).collect();

    if addresses.is_empty() {
        vec![header]
    } else {
        addresses
    }
}
