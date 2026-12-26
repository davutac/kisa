use super::bodies::{Part, allows_images, show_images};
use super::*;
use crate::data::{summaries, trusted_senders};
use crate::scenes::{find_thread, started};
use kisa_contracts::{
    AiProvider, AiSettings, LabelId, MailboxPlace, ThreadMessage, TrustedImageSender,
};
use kisa_fake::{Method, Scenario};
use kisa_shared::places::place_key;

const SENDER: &str = "Letters <letters@quill.example>";
const PICTURE: &str = r#"<p>Hello</p><img src="https://quill.example/open.gif">"#;

/// The open conversation's first message, from a sender the server vouched for, with a remote image.
fn with_picture(ui: &mut Ui) -> ThreadMessage {
    let thread = ui.reader_mut(MAIN).thread.as_mut().expect("it is loaded");
    let message = &mut thread.messages[0];
    message.from = SENDER.to_owned();
    message.sender_authenticated = true;
    message.body.html = Some(PICTURE.to_owned());
    message.clone()
}

fn trust(ui: &Ui, account_id: &AccountId) {
    let sender = TrustedImageSender {
        account_id: account_id.clone(),
        sender_email: "letters@quill.example".to_owned(),
    };
    trusted_senders::trust(ui, MAIN, sender);
}

fn open_first(ui: &mut Ui, subject: &str, tx: &mut Tx) -> ThreadKey {
    let key = find_thread(ui, subject);
    open(ui, key.clone(), tx);
    key
}

#[test]
fn images_load_for_the_message_they_were_asked_for_and_no_other() {
    let (mut ui, _fake) = started(Scenario::Reference);
    let tx = &mut Tx::default();
    open_first(&mut ui, "Rebrand", tx);
    ui.settle(tx);
    let message = with_picture(&mut ui);
    let other = ui
        .reader(MAIN)
        .and_then(|r| r.thread())
        .expect("loaded")
        .messages[1]
        .clone();
    assert!(!allows_images(&ui, MAIN, &message, Part::Own));

    show_images(&mut ui, MAIN, &message.id, tx);
    assert!(allows_images(&ui, MAIN, &message, Part::Own));
    assert!(allows_images(&ui, MAIN, &message, Part::Quote(0)));
    assert!(!allows_images(&ui, MAIN, &message, Part::Forwarded));
    assert!(!allows_images(&ui, MAIN, &other, Part::Own));

    // Asked for once, not for good.
    close(&mut ui, MAIN, tx);
    open_first(&mut ui, "Rebrand", tx);
    ui.settle(tx);
    let message = with_picture(&mut ui);
    assert!(!allows_images(&ui, MAIN, &message, Part::Own));
}

#[test]
fn a_trusted_sender_counts_only_in_its_account_and_only_when_vouched_for() {
    let (mut ui, _fake) = started(Scenario::Reference);
    let tx = &mut Tx::default();
    let key = open_first(&mut ui, "Rebrand", tx);
    ui.settle(tx);
    let mut message = with_picture(&mut ui);

    let accounts = ui.data.accounts.ids();
    let other = accounts.iter().find(|id| **id != key.account_id);
    trust(&ui, other.expect("the world has several accounts"));
    ui.settle(tx);
    assert!(!allows_images(&ui, MAIN, &message, Part::Own));

    trust(&ui, &key.account_id);
    ui.settle(tx);
    assert!(allows_images(&ui, MAIN, &message, Part::Own));
    assert!(!allows_images(&ui, MAIN, &message, Part::Forwarded));

    message.sender_authenticated = false;
    assert!(!allows_images(&ui, MAIN, &message, Part::Own));
    message.sender_authenticated = true;
    message.label_ids = vec![LabelId::new("SPAM").expect("not empty")];
    assert!(!allows_images(&ui, MAIN, &message, Part::Own));
}

#[test]
fn a_late_answer_does_not_show_in_the_conversation_opened_since() {
    let (mut ui, fake) = started(Scenario::Reference);
    let tx = &mut Tx::default();
    fake.hold(Method::LoadThread);
    let first = open_first(&mut ui, "Rebrand", tx);
    let second = open_first(&mut ui, "Type Notes", tx);
    fake.release(Method::LoadThread);
    ui.settle(tx);

    let thread = ui.reader(MAIN).and_then(State::thread).expect("loaded");
    assert_eq!(thread.thread_id, second.thread_id);
    assert_ne!(thread.thread_id, first.thread_id);
}

#[test]
fn a_change_reaches_the_open_conversation_only_from_its_own_account() {
    let (mut ui, fake) = started(Scenario::CollidingAccounts);
    let tx = &mut Tx::default();
    let accounts = ui.data.accounts.ids();
    let page = |ui: &Ui, account_id: &AccountId| {
        let found = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let answer = std::sync::Arc::clone(&found);
        let request = kisa_contracts::ThreadPageRequest {
            account_ids: vec![account_id.clone()],
            ..Default::default()
        };
        let done = Box::new(
            move |reply: kisa_contracts::Reply<kisa_contracts::ThreadPage>| {
                *answer.lock().expect("no panic") = reply.expect("a page").threads;
            },
        );
        ui.service().list_cached_thread_page(request, done);
        found.lock().expect("no panic").clone()
    };
    let own = page(&ui, &accounts[0]);
    let theirs = page(&ui, &accounts[1]);
    let (mine, mut other) = own
        .iter()
        .find_map(|a| {
            Some((
                a.clone(),
                theirs.iter().find(|b| b.thread_id == a.thread_id)?.clone(),
            ))
        })
        .expect("the accounts share a thread id");
    open(&mut ui, mine.key(), tx);
    ui.settle(tx);
    fake.clear_calls();

    other.labels = vec!["Other account".to_owned()];
    other.places = vec![place_key(&MailboxPlace::Label("Other account".to_owned()))];
    other.message_count += 1;
    threads_changed(&mut ui, MAIN, &[ThreadListChange::Upsert(other)], tx);
    ui.settle(tx);

    let thread = ui.reader(MAIN).and_then(State::thread).expect("loaded");
    assert_eq!(thread.account_id, accounts[0]);
    assert!(!thread.labels.contains(&"Other account".to_owned()));
    assert!(
        fake.calls()
            .iter()
            .all(|call| call.method != Method::LoadThread)
    );
}

/// As when the pointer stays on its row for a while.
fn rest_on(ui: &mut Ui, key: &ThreadKey, tx: &mut Tx) {
    ahead::expect(ui, Some(key), ahead::DWELL);
    ui.run_jobs(MAIN, 0.0, tx);
    ui.run_jobs(MAIN, 1.0, tx);
}

/// Resting on a row is not opening it: the server is told nothing, and neither is the sender, whose
/// images would load by themselves once it is opened.
#[test]
fn a_conversation_made_ready_ahead_stays_unread_and_loads_no_images() {
    let (mut ui, fake) = started(Scenario::Reference);
    let tx = &mut Tx::default();
    let key = find_thread(&ui, "Rebrand");
    fake.clear_calls();

    rest_on(&mut ui, &key, tx);
    let asked: Vec<_> = fake.calls().iter().map(|call| call.method).collect();
    assert_eq!(asked, [Method::PeekThread]);
    assert!(ui.reader(MAIN).is_none());

    trust(&ui, &key.account_id);
    ui.settle(tx);
    let opening = ui.main().ahead.opening_of(&key).expect("it is ready");
    ahead::within(&mut ui, MAIN, opening, tx, |ui, _| {
        let message = with_picture(ui);
        assert!(!allows_images(ui, MAIN, &message, Part::Own));
    });

    open(&mut ui, key, tx);
    let message = with_picture(&mut ui);
    assert!(allows_images(&ui, MAIN, &message, Part::Own));
}

#[test]
fn what_was_made_ready_goes_with_a_change_and_with_the_accounts() {
    let (mut ui, _fake) = started(Scenario::Reference);
    let tx = &mut Tx::default();
    let key = find_thread(&ui, "Rebrand");
    let is_ready = |ui: &Ui| ui.main().ahead.opening_of(&key).is_some();

    rest_on(&mut ui, &key, tx);
    assert!(is_ready(&ui));
    ahead::threads_changed(&mut ui, &[ThreadListChange::Remove(key.clone())]);
    assert!(!is_ready(&ui));

    rest_on(&mut ui, &key, tx);
    assert!(is_ready(&ui));
    crate::data::accounts::set(&mut ui, Vec::new(), tx);
    assert!(!is_ready(&ui));
}

/// What AI said of one account's mail, or still says, must not show in another's or outlive it.
#[test]
fn a_summary_stays_with_the_conversation_of_its_account() {
    let (mut ui, fake) = started(Scenario::CollidingAccounts);
    let tx = &mut Tx::default();
    let settings = AiSettings {
        active_provider: Some(AiProvider::Claude),
        ..AiSettings::default()
    };
    crate::data::ai::save_settings(&mut ui, MAIN, settings, |_, _, _| {});
    ui.settle(tx);
    // Both accounts have a conversation with this id.
    let first = open_first(&mut ui, "", tx);
    ui.settle(tx);
    let mut own = ui.data.accounts.ids();
    own.retain(|account_id| *account_id != first.account_id);
    let second = ThreadKey {
        account_id: own.remove(0),
        ..first.clone()
    };
    let thread = |ui: &Ui| {
        let reader = ui.reader(MAIN).expect("open");
        reader.thread().expect("loaded").clone()
    };

    let of_first = thread(&ui);
    summaries::ask(&mut ui, MAIN, &of_first);
    ui.settle(tx);
    assert!(ui.data.summaries.is_shown(&first));
    assert!(!ui.data.summaries.is_shown(&second));

    open(&mut ui, second.clone(), tx);
    ui.settle(tx);
    fake.hold(Method::SummarizeThread);
    let of_second = thread(&ui);
    summaries::ask(&mut ui, MAIN, &of_second);
    ui.settle(tx);
    assert!(ui.data.summaries.is_asking(&second));

    crate::data::accounts::set(&mut ui, Vec::new(), tx);
    fake.release(Method::SummarizeThread);
    ui.settle(tx);
    for key in [&first, &second] {
        assert!(ui.data.summaries.get(key).is_none());
    }
}
