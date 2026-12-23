//! Address suggestions for composing.

use std::sync::mpsc;

use futures::{FutureExt, poll};
use kisa_contracts::{AddressRole, SenderSuggestion, SenderSuggestionRequest, ThreadId};
use kisa_db::Mode;
use kisa_mail::ids::{MessageId, SystemLabel};
use kisa_mail::store::{
    MailAddress, MailboxBatch, MailboxProgress, MessageLocation, MessageMetadata,
};
use kisa_store::correspondents::{CorrespondentCache, MAX_CORRESPONDENTS_PER_ACCOUNT};

use crate::support::{Message, ONE, TWO, TestDb, account, accounts, message, thread};

fn request(scope: &[&str], query: &str) -> SenderSuggestionRequest {
    SenderSuggestionRequest {
        account_ids: accounts(scope),
        limit: Some(50),
        query: Some(query.to_owned()),
        role: Some(AddressRole::Correspondent),
    }
}

async fn suggest(
    cache: &CorrespondentCache,
    test: &TestDb,
    scope: &[&str],
    query: &str,
) -> Vec<SenderSuggestion> {
    cache
        .suggest(&test.db, request(scope, query))
        .await
        .unwrap()
}

fn addresses(suggestions: &[SenderSuggestion]) -> Vec<&str> {
    suggestions.iter().map(|person| &*person.address).collect()
}

fn mailbox(address: &str, name: Option<&str>) -> MailAddress {
    MailAddress {
        address: address.to_owned(),
        name: name.map(str::to_owned),
    }
}

/// Newly fetched mail, one message for each sender.
fn batch(senders: impl IntoIterator<Item = MailAddress>, to: &[&str]) -> MailboxBatch {
    let messages = senders
        .into_iter()
        .enumerate()
        .map(|(index, from)| MessageMetadata {
            bcc: Vec::new(),
            cc: Vec::new(),
            first_reference: None,
            from,
            in_reply_to: None,
            message_id: MessageId::new(format!("new-{index}")).unwrap(),
            otp_headers: None,
            received_at: 0,
            reply_to: None,
            rfc822_message_id: None,
            sent_at: None,
            size: 0,
            subject: String::new(),
            thread_id: ThreadId::new("new").unwrap(),
            to: to.iter().map(|address| (*address).to_owned()).collect(),
        })
        .collect();

    MailboxBatch {
        locations: Vec::new(),
        messages,
        path: "INBOX".to_owned(),
        progress: MailboxProgress::default(),
        uid_validity: 1,
    }
}

async fn seeded(mode: Mode) -> TestDb {
    let test = TestDb::open_with(mode);
    test.add_threads([
        thread(ONE, "spam", &["SPAM"]),
        // The same id in an account where it is not spam.
        thread(TWO, "spam", &["INBOX"]),
    ])
    .await;
    test.add_messages([
        Message {
            bcc: vec!["blind@example.com"],
            cc: vec!["copy@example.com"],
            from: ("alice@example.com", Some("Alice")),
            to: vec!["bob@example.com"],
            ..message(ONE, "1", "1")
        },
        Message {
            from: ("alice@example.com", Some("Alice")),
            to: vec!["bob@example.com"],
            ..message(ONE, "2", "2")
        },
        Message {
            from: ("junk@example.com", Some("Junk")),
            ..message(ONE, "3", "spam")
        },
        Message {
            from: ("other@example.com", Some("Other")),
            to: vec!["BOB@example.com"],
            ..message(TWO, "3", "spam")
        },
    ])
    .await;

    test
}

#[tokio::test]
async fn every_address_field_counts_for_its_own_account() {
    let test = seeded(Mode::Inline).await;
    let cache = CorrespondentCache::default();
    cache
        .suggest(&test.db, request(&[ONE, TWO], ""))
        .await
        .unwrap();

    let one = suggest(&cache, &test, &[ONE], "").await;
    assert_eq!(
        addresses(&one),
        [
            "alice@example.com",
            "bob@example.com",
            "blind@example.com",
            "copy@example.com"
        ]
    );
    assert_eq!(
        (one[0].message_count, one[0].name.as_deref()),
        (2, Some("Alice"))
    );
    assert_eq!(one[1].name, None);
    assert_eq!(
        addresses(&suggest(&cache, &test, &[TWO], "").await),
        ["BOB@example.com", "other@example.com"]
    );
    assert!(suggest(&cache, &test, &[ONE], "other").await.is_empty());

    // Together, one suggestion for an address both know, with its mail added up.
    let both = suggest(&cache, &test, &[ONE, TWO], "bob").await;
    assert_eq!(
        (addresses(&both), both[0].message_count),
        (vec!["bob@example.com"], 3)
    );
}

#[tokio::test]
async fn new_mail_adds_to_a_loaded_account_and_spam_does_not() {
    let test = seeded(Mode::Inline).await;
    let cache = CorrespondentCache::default();
    suggest(&cache, &test, &[ONE], "").await;

    let mut spam = batch([mailbox("new-spam@example.com", None)], &[]);
    spam.locations = vec![MessageLocation {
        flags: Vec::new(),
        label_ids: vec![SystemLabel::Spam.into()],
        message_id: spam.messages[0].message_id.clone(),
        modseq: None,
        uid: 1,
    }];
    cache.remember_batch(&account(ONE), &spam);
    cache.remember_batch(
        &account(ONE),
        &batch(
            [mailbox("new@example.com", Some("New Sender"))],
            &["latest@example.com"],
        ),
    );
    // Not loaded, so its database is what will be read.
    cache.remember_batch(
        &account(TWO),
        &batch([mailbox("new@example.com", None)], &[]),
    );

    let new = suggest(&cache, &test, &[ONE], "new").await;
    assert_eq!(addresses(&new), ["new@example.com"]);
    assert_eq!(new[0].name.as_deref(), Some("New Sender"));
    assert!(suggest(&cache, &test, &[TWO], "new").await.is_empty());

    // A forgotten account is read again, and the database never had this mail.
    cache.forget(&account(ONE));
    assert!(suggest(&cache, &test, &[ONE], "new").await.is_empty());
}

#[tokio::test]
async fn letters_match_in_order_and_the_closest_comes_before_the_limit() {
    let test = TestDb::open();
    let cache = CorrespondentCache::default();
    suggest(&cache, &test, &[ONE], "").await;
    cache.remember_batch(
        &account(ONE),
        &batch(
            [
                mailbox("dana.t@example.com", None),
                mailbox("ines@example.com", Some("Dario Toma")),
            ],
            &["dt@example.com", "nobody@example.com"],
        ),
    );

    assert_eq!(
        addresses(&suggest(&cache, &test, &[ONE], "DT").await),
        ["dt@example.com", "dana.t@example.com", "ines@example.com"]
    );
    assert_eq!(
        addresses(&suggest(&cache, &test, &[ONE], "dt@").await),
        ["dt@example.com", "dana.t@example.com"]
    );
    let closest = SenderSuggestionRequest {
        limit: Some(1),
        ..request(&[ONE], "dt@")
    };
    assert_eq!(
        addresses(&cache.suggest(&test.db, closest).await.unwrap()),
        ["dt@example.com"]
    );
}

/// Blocks the database's reading thread until the sender is used or dropped, so that a load begun
/// after it is surely still waiting.
fn hold_reader(test: &TestDb) -> mpsc::Sender<()> {
    let (release, held) = mpsc::channel::<()>();
    // Polled once, the job is in the queue, and it runs though nobody waits for its answer.
    let held = test
        .db
        .read("Could not wait", move |_| {
            let _ = held.recv();
            Ok(())
        })
        .now_or_never();
    assert!(held.is_none());

    release
}

#[tokio::test]
async fn mail_that_arrives_during_a_load_is_not_missed() {
    let test = seeded(Mode::Threads).await;
    let cache = CorrespondentCache::default();
    let release = hold_reader(&test);
    let mut load = Box::pin(cache.suggest(&test.db, request(&[ONE], "new")));
    assert!(poll!(&mut load).is_pending());

    cache.remember_batch(
        &account(ONE),
        &batch([mailbox("new@example.com", None)], &[]),
    );
    drop(release);

    assert_eq!(addresses(&load.await.unwrap()), ["new@example.com"]);
}

#[tokio::test]
async fn an_account_disconnected_during_a_load_does_not_come_back() {
    let test = seeded(Mode::Threads).await;
    let cache = CorrespondentCache::default();
    let release = hold_reader(&test);
    let mut load = Box::pin(cache.suggest(&test.db, request(&[ONE], "alice")));
    assert!(poll!(&mut load).is_pending());

    cache.forget(&account(ONE));
    drop(release);

    assert!(load.await.unwrap().is_empty());
}

#[tokio::test]
async fn a_load_given_up_does_not_block_the_next() {
    let test = seeded(Mode::Threads).await;
    let cache = CorrespondentCache::default();
    let release = hold_reader(&test);
    let mut load = Box::pin(cache.suggest(&test.db, request(&[ONE], "alice")));
    assert!(poll!(&mut load).is_pending());
    drop(load);
    drop(release);

    assert_eq!(
        addresses(&suggest(&cache, &test, &[ONE], "alice").await),
        ["alice@example.com"]
    );
}

#[tokio::test]
async fn an_account_remembers_a_bounded_number_of_people() {
    let test = TestDb::open();
    let cache = CorrespondentCache::default();
    let person = |index: usize| mailbox(&format!("person-{index:05}@example.com"), None);
    // The most mailed are kept, wherever they stood.
    test.add_messages((0..2).map(|index| Message {
        from: ("zed@example.com", None),
        ..message(ONE, format!("{index}"), "t")
    }))
    .await;
    suggest(&cache, &test, &[ONE], "").await;
    cache.remember_batch(
        &account(ONE),
        &batch((0..=MAX_CORRESPONDENTS_PER_ACCOUNT).map(person), &[]),
    );

    assert_eq!(
        addresses(&suggest(&cache, &test, &[ONE], "").await)[0],
        "zed@example.com"
    );
    for (index, is_kept) in [(9_998, true), (9_999, false), (10_000, false)] {
        let found = suggest(&cache, &test, &[ONE], &person(index).address).await;
        assert_eq!(!found.is_empty(), is_kept, "{index}");
    }
}
