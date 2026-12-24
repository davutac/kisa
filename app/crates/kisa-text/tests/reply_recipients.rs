use kisa_text::address::{AddressHeaders, parse_email_address_list};
use kisa_text::reply_recipients::{
    MessageAction, ReplyRecipients, initial_reply_recipients, should_show_reply_all,
};

fn from(address: &str) -> AddressHeaders<'_> {
    AddressHeaders {
        from: address,
        ..AddressHeaders::default()
    }
}

#[test]
fn rejects_the_whole_delivery_list_if_a_recipient_would_be_silently_shortened() {
    assert!(parse_email_address_list("first@example.com, name@@other@example.com").is_empty());
    assert!(parse_email_address_list("first@example.com@").is_empty());
}

#[test]
fn keeps_all_intended_recipients_when_a_list_mixes_bare_and_named_addresses() {
    assert_eq!(
        parse_email_address_list("first@example.com; Alex <alex+work@example.com>"),
        ["first@example.com", "alex+work@example.com"]
    );
}

#[test]
fn uses_the_latest_sender_and_latest_to_and_cc_recipients_for_reply_all() {
    let latest = AddressHeaders {
        cc: Some("ALICE@example.com, Bob <bob@example.com>"),
        reply_to: Some("replies@example.com"),
        to: Some("Me <me@example.com>, Alice <alice@example.com>"),
        ..from("Sender <sender@example.com>")
    };

    assert_eq!(
        initial_reply_recipients("ME@example.com", MessageAction::ReplyAll, &latest),
        ReplyRecipients {
            cc: vec!["bob@example.com"],
            to: vec!["replies@example.com", "alice@example.com"],
        }
    );
}

#[test]
fn uses_only_the_latest_message_for_reply() {
    let latest = AddressHeaders {
        reply_to: Some("team@example.com"),
        ..from("bob@example.com")
    };

    assert_eq!(
        initial_reply_recipients("me@example.com", MessageAction::Reply, &latest).to,
        ["team@example.com"]
    );
}

#[test]
fn leaves_recipients_empty_for_forward() {
    let latest = AddressHeaders {
        cc: Some("copy@example.com"),
        to: Some("me@example.com"),
        ..from("sender@example.com")
    };

    assert_eq!(
        initial_reply_recipients("me@example.com", MessageAction::Forward, &latest),
        ReplyRecipients::default()
    );
}

#[test]
fn hides_reply_all_when_the_sender_is_the_only_other_target() {
    let message = AddressHeaders {
        to: Some("Me <me@example.com>"),
        ..from("Sender <sender@example.com>")
    };

    assert!(!should_show_reply_all("me@example.com", &message));
}

#[test]
fn shows_reply_all_for_another_to_or_cc_recipient() {
    let to_message = AddressHeaders {
        to: Some("me@example.com, teammate@example.com"),
        ..from("sender@example.com")
    };
    let cc_message = AddressHeaders {
        cc: Some("teammate@example.com"),
        to: Some("me@example.com"),
        ..from("sender@example.com")
    };

    assert!(should_show_reply_all("me@example.com", &to_message));
    assert!(should_show_reply_all("me@example.com", &cc_message));
}

#[test]
fn ignores_self_duplicate_and_bcc_addresses() {
    let message = AddressHeaders {
        bcc: Some("hidden@example.com"),
        cc: Some("ME@example.com, SENDER@example.com"),
        to: Some("me@example.com"),
        ..from("Sender <sender@example.com>")
    };

    assert!(!should_show_reply_all("me@example.com", &message));
}

#[test]
fn uses_the_to_list_when_the_account_sent_the_message() {
    let one_recipient = AddressHeaders {
        to: Some("one@example.com"),
        ..from("me@example.com")
    };
    let several_recipients = AddressHeaders {
        to: Some("one@example.com, two@example.com"),
        ..from("me@example.com")
    };

    assert!(!should_show_reply_all("me@example.com", &one_recipient));
    assert!(should_show_reply_all("me@example.com", &several_recipients));
}
