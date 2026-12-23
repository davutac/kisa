//! Credentials, codes and message content stay out of logs, and an abandoned sign-in saves
//! nothing.

mod support;

use kisa_contracts::{
    AccountSetupService, AppPassword, KisaService, MailServer, MailServers, PasswordAccountSetup,
    ServerSecurity, Zeroizing,
};
use kisa_fake::{FakeKisaService, Method, Scenario};
use support::*;

const NEW: &str = "maya@new.example";
const PASSWORD: &str = "a-dummy-password";
const ADDRESS: &str = "maya@fernhill.example";

fn sign_in(setup: &dyn AccountSetupService) -> Answer<()> {
    let server = |host: &str, port| MailServer {
        host: host.into(),
        port,
        security: ServerSecurity::Tls,
    };
    let request = PasswordAccountSetup {
        email: NEW.into(),
        name: None,
        password: AppPassword::new(Zeroizing::new(PASSWORD.into())).expect("a password"),
        servers: Some(MailServers {
            imap: server("imap.new.example", 993),
            smtp: server("smtp.new.example", 465),
        }),
    };

    Answer::of(|done| setup.submit(request, done))
}

fn addresses(service: &FakeKisaService) -> Vec<String> {
    get(|done| service.list_accounts(done))
        .iter()
        .map(|account| account.account_id.to_string())
        .collect()
}

#[test]
fn the_log_of_calls_and_the_events_hold_no_secrets_or_content() {
    let service = FakeKisaService::with(Scenario::Reference);
    let events = Events::of(&service);
    let setup = service.account_setup(None).expect("a setup window");
    assert!(sign_in(&*setup).reply().is_ok());
    assert!(addresses(&service).contains(&NEW.to_owned()));

    search(&service, &[ADDRESS], "a private search");
    let mut message = draft(ADDRESS, "draft", "A private subject");
    message.to = vec!["private@recipient.example".into()];
    let sent = send(&service, &message);
    service.advance(std::time::Duration::from_secs(10));
    assert!(sent.reply().is_ok());

    let logged = format!("{:?} {:?}", service.calls(), events.take());
    assert!(logged.contains("SendMessage") && logged.contains("ThreadListUpdated"));

    for secret in [
        PASSWORD,
        BODY,
        "A private subject",
        "a private search",
        "private@recipient.example",
    ] {
        assert!(!logged.contains(secret), "{secret} was logged");
    }
}

#[test]
fn a_code_is_copied_but_never_answered_or_logged() {
    let service = FakeKisaService::with(Scenario::Reference);
    let with_code = listed(
        &service,
        "maya.lindqvist@gmail.example",
        kisa_contracts::Mailbox::Inbox,
    )
    .into_iter()
    .find(|thread| thread.has_one_time_code)
    .expect("a conversation with a code");
    get(|done| service.copy_one_time_code(with_code.key(), done));

    let logged = format!("{with_code:?} {:?}", service.calls());
    assert!(logged.contains("CopyOneTimeCode"));

    for code in ["738251", "594603", "042817"] {
        assert!(!logged.contains(code));
    }
}

#[test]
fn closing_the_setup_window_during_a_sign_in_saves_nothing() {
    let service = FakeKisaService::with(Scenario::Reference);
    let before = addresses(&service);
    service.hold(Method::AccountSetupSubmit);
    let setup = service.account_setup(None).expect("a setup window");
    let answer = sign_in(&*setup);
    assert!(answer.is_waiting());

    setup.close();
    assert_eq!(
        answer.reply().map_err(|error| error.message().to_owned()),
        Err("Account setup was closed".into())
    );

    service.release(Method::AccountSetupSubmit);
    assert_eq!(addresses(&service), before);
}

#[test]
fn a_window_for_one_account_cannot_sign_in_another() {
    let service = FakeKisaService::with(Scenario::Reference);
    let before = addresses(&service);
    let setup = service
        .account_setup(Some(&account(ADDRESS)))
        .expect("a sign-in window");

    assert_eq!(
        sign_in(&*setup)
            .reply()
            .map_err(|error| error.message().to_owned()),
        Err("This window signs in to another account.".into())
    );
    assert_eq!(addresses(&service), before);
}
