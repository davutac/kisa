//! Which server gets an account's password.

use kisa_contracts::{AccountProvider, ServerSecurity};
use kisa_shared::mail_servers::{
    ACCOUNT_SETUP_HELP_URLS, MailPreset, is_microsoft_consumer_address, is_microsoft_mail_host,
    microsoft_servers, shown_provider,
};

#[test]
fn an_address_finds_its_providers_servers() {
    assert_eq!(
        MailPreset::for_address("me@Gmail.com "),
        Some(MailPreset::Gmail)
    );
    assert_eq!(
        MailPreset::for_address("me@me.com"),
        Some(MailPreset::Icloud)
    );
    // The last `@` starts the domain.
    assert_eq!(MailPreset::for_address("me@gmail.com@evil.test"), None);
    assert_eq!(MailPreset::for_address("gmail.com"), None);
    assert_eq!(MailPreset::for_address("me@outlook.com"), None);

    let gmail = MailPreset::Gmail.servers();
    let icloud = MailPreset::Icloud.servers();
    assert_eq!(
        (gmail.imap.host.as_str(), gmail.imap.port),
        ("imap.gmail.com", 993)
    );
    assert_eq!(
        (gmail.smtp.host.as_str(), gmail.smtp.port),
        ("smtp.gmail.com", 465)
    );
    assert_eq!(gmail.smtp.security, ServerSecurity::Tls);
    assert_eq!(
        (icloud.imap.host.as_str(), icloud.imap.port),
        ("imap.mail.me.com", 993)
    );
    assert_eq!(
        (icloud.smtp.host.as_str(), icloud.smtp.port),
        ("smtp.mail.me.com", 587)
    );
    assert_eq!(icloud.smtp.security, ServerSecurity::StartTls);
}

#[test]
fn microsoft_addresses_are_told_from_look_alikes() {
    for address in [
        "me@outlook.com",
        "me@Hotmail.co.uk",
        "me@live.de",
        "me@msn.com",
        "me@windowslive.com",
        "me@outlook.com.au",
    ] {
        assert!(is_microsoft_consumer_address(address), "{address}");
    }

    for address in [
        "me@gmail.com",
        "me@contoso.example",
        "me@notoutlook.com",
        "me@mail.outlook-fans.example",
        "me@sub.hotmail.example.org",
        "outlook",
        "me@outlook",
    ] {
        assert!(!is_microsoft_consumer_address(address), "{address}");
    }

    let consumer = microsoft_servers("me@outlook.com");
    assert_eq!(
        (consumer.imap.host.as_str(), consumer.imap.port),
        ("outlook.office365.com", 993)
    );
    assert_eq!(
        (consumer.smtp.host.as_str(), consumer.smtp.port),
        ("smtp-mail.outlook.com", 587)
    );
    assert_eq!(consumer.smtp.security, ServerSecurity::StartTls);
    assert_eq!(
        microsoft_servers("me@contoso.example").smtp.host,
        "smtp.office365.com"
    );
}

#[test]
fn servers_are_told_from_look_alikes() {
    assert!(is_microsoft_mail_host(" Outlook.Office365.com "));
    assert!(is_microsoft_mail_host("imap-mail.outlook.com"));
    assert!(!is_microsoft_mail_host("outlook.office365.com.example.org"));
    assert!(!is_microsoft_mail_host("notoutlook.com"));
    assert!(!is_microsoft_mail_host("imap.gmail.com"));

    for (stored, host, shown) in [
        (
            AccountProvider::Gmail,
            "imap.gmail.com",
            AccountProvider::Gmail,
        ),
        (
            AccountProvider::Outlook,
            "outlook.office365.com",
            AccountProvider::Outlook,
        ),
        (
            AccountProvider::Imap,
            " IMAP.gmail.com ",
            AccountProvider::Gmail,
        ),
        (
            AccountProvider::Imap,
            "imap.mail.me.com",
            AccountProvider::Icloud,
        ),
        (
            AccountProvider::Imap,
            "imap.fastmail.com",
            AccountProvider::Imap,
        ),
        (
            AccountProvider::Imap,
            "imap.gmail.com.evil.test",
            AccountProvider::Imap,
        ),
    ] {
        assert_eq!(shown_provider(stored, host), shown, "{host}");
    }
}

#[test]
fn the_setup_window_links_only_to_the_providers_over_https() {
    assert_eq!(
        ACCOUNT_SETUP_HELP_URLS.map(|url| url.split('/').take(3).collect::<Vec<_>>().join("/")),
        [
            "https://myaccount.google.com",
            "https://support.apple.com",
            "https://support.microsoft.com",
        ]
    );
}
