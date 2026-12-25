//! Search over the local index.

use kisa_contracts::{
    AddressRole, SearchField, SearchFilter, SearchRequest, SearchResults, SenderSuggestionRequest,
};
use kisa_store::search::{search_threads, suggest_senders};

use crate::support::{
    Message, NOW, ONE, TWO, TestDb, Thread, accounts, ids, message, names, thread,
};

const DAY: i64 = 86_400_000;

fn filter(field: SearchField, value: &str) -> SearchFilter {
    SearchFilter {
        field,
        value: value.to_owned(),
    }
}

async fn search(
    test: &TestDb,
    scope: &[&str],
    text: &str,
    filters: Vec<SearchFilter>,
) -> SearchResults {
    let request = SearchRequest {
        account_ids: accounts(scope),
        filters,
        text: Some(text.to_owned()),
        ..SearchRequest::default()
    };

    search_threads(&test.db, request, NOW).await.unwrap()
}

async fn seeded() -> TestDb {
    let test = TestDb::open();
    test.add_threads([
        thread(ONE, "inbox", &["INBOX", "u:Important"]).at(2),
        Thread {
            snippet: "Archived <thread> it's",
            ..thread(ONE, "archived", &["u:Important"]).at(1)
        },
        thread(ONE, "spam", &["SPAM", "UNREAD"]).at(3),
        thread(ONE, "folder", &["u:Spam"]).at(4),
        thread(ONE, "starred", &["STARRED"]).at(7),
        thread(ONE, "trashed-star", &["STARRED", "TRASH"]).at(6),
        thread(ONE, "folder-star", &["u:starred"]).at(5),
    ])
    .await;
    test.add_messages([Message {
        subject: "Spam needle",
        ..message(ONE, "spam", "spam")
    }])
    .await;

    test
}

#[tokio::test]
async fn labels_match_by_name_and_folders_never_as_mailboxes() {
    let test = seeded().await;
    let found = async |field, value: &str| {
        let found = search(&test, &[ONE], "", vec![filter(field, value)]).await;

        ids(&found.threads).join(" ")
    };

    assert_eq!(found(SearchField::Label, "inbox").await, "inbox");
    assert_eq!(
        found(SearchField::Label, "important").await,
        "inbox archived"
    );
    assert_eq!(found(SearchField::Label, "u:Spam").await, "folder");
    // The Starred place leaves Trash out; being starred does not.
    assert_eq!(found(SearchField::Label, "starred").await, "starred");
    assert_eq!(
        found(SearchField::Is, "starred").await,
        "starred trashed-star"
    );
}

#[tokio::test]
async fn a_result_shows_its_snippet_as_stored() {
    let test = seeded().await;
    let found = search(
        &test,
        &[ONE],
        "",
        vec![filter(SearchField::Label, "important")],
    )
    .await;

    assert_eq!(found.threads[1].snippet, "Archived <thread> it's");
}

#[tokio::test]
async fn spam_is_found_only_by_a_search_that_names_it() {
    let test = seeded().await;
    let in_spam = || vec![filter(SearchField::Label, "spam")];

    let everything = search(&test, &[ONE], "", Vec::new()).await;
    assert!(!ids(&everything.threads).contains(&"spam"));
    assert!(
        search(&test, &[ONE], "needle", Vec::new())
            .await
            .threads
            .is_empty()
    );
    assert_eq!(
        ids(&search(&test, &[ONE], "", in_spam()).await.threads),
        ["spam"]
    );
    assert_eq!(
        ids(&search(&test, &[ONE], "needle", in_spam()).await.threads),
        ["spam"]
    );
}

#[tokio::test]
async fn accounts_with_the_same_ids_find_only_their_own_mail() {
    let test = TestDb::open();
    test.add_threads([ONE, TWO].map(|account| thread(account, "t", &["INBOX"])))
        .await;
    test.add_messages([
        Message {
            subject: "Lighthouse",
            ..message(ONE, "m", "t")
        },
        Message {
            subject: "Harbour",
            from: ("captain@example.com", Some("Captain")),
            ..message(TWO, "m", "t")
        },
    ])
    .await;
    let from = |value| vec![filter(SearchField::From, value)];

    let light = search(&test, &[ONE, TWO], "light", Vec::new()).await;
    assert_eq!(names(&light.threads), ["one@example.com:t"]);
    assert!(
        search(&test, &[TWO], "light", Vec::new())
            .await
            .threads
            .is_empty()
    );
    let captain = search(&test, &[ONE, TWO], "", from("capt")).await;
    assert_eq!(names(&captain.threads), ["two@example.com:t"]);
    assert!(
        search(&test, &[ONE], "", from("capt"))
            .await
            .threads
            .is_empty()
    );
    assert!(
        search(&test, &[], "light", Vec::new())
            .await
            .threads
            .is_empty()
    );
}

#[tokio::test]
async fn one_message_has_to_match_the_days_and_everything_else() {
    let test = TestDb::open();
    test.add_threads([
        // Goes on after the days asked for, which its own time does not tell.
        thread(ONE, "long", &["INBOX"]).at(9 * DAY),
        thread(ONE, "first-day", &["INBOX"]).at(2 * DAY),
        thread(ONE, "day-after", &["INBOX"]).at(4 * DAY),
        thread(ONE, "spam", &["SPAM"]).at(3 * DAY),
        thread(TWO, "long", &["INBOX"]).at(3 * DAY),
    ])
    .await;
    let received = |account, id: &'static str, thread, address, at| Message {
        from: (address, None),
        received_at: at,
        subject: "Invoice",
        ..message(account, id, thread)
    };
    test.add_messages([
        received(ONE, "a", "long", "ada@example.com", 3 * DAY),
        received(ONE, "b", "long", "bob@example.com", 9 * DAY),
        received(ONE, "c", "first-day", "bob@example.com", 2 * DAY),
        received(ONE, "d", "day-after", "ada@example.com", 4 * DAY),
        received(ONE, "e", "spam", "ada@example.com", 3 * DAY),
        received(TWO, "a", "long", "ada@example.com", 3 * DAY),
    ])
    .await;
    let found = async |text: &str, filters, from, before| {
        let request = SearchRequest {
            account_ids: accounts(&[ONE]),
            filters,
            received_before: before,
            received_from: from,
            text: Some(text.to_owned()),
            ..SearchRequest::default()
        };
        let found = search_threads(&test.db, request, NOW).await.unwrap();
        let mut found = names(&found.threads);
        found.sort_unstable();
        found.join(" ")
    };
    let from = |value| vec![filter(SearchField::From, value)];
    let (start, end) = (Some(2 * DAY), Some(4 * DAY));

    let both = "one@example.com:first-day one@example.com:long";
    assert_eq!(found("", Vec::new(), start, end).await, both);
    assert_eq!(found("invoice", Vec::new(), start, end).await, both);
    // Bob wrote in it too, but on another day.
    assert_eq!(
        found("", from("bob"), start, end).await,
        "one@example.com:first-day"
    );
    assert_eq!(
        found("", from("ada"), end, None).await,
        "one@example.com:day-after"
    );
    assert_eq!(found("", Vec::new(), None, start).await, "");
}

#[tokio::test]
async fn words_rank_the_subject_above_the_body_and_the_newer_of_two_alike() {
    let test = TestDb::open();
    let conversations = [
        ("old-subject", NOW - 180 * DAY, "Invoice", "Text"),
        ("new-subject", NOW - DAY, "Invoice", "Text"),
        ("new-body", NOW, "Hello", "About the invoice"),
        ("newest", NOW, "Hello", "Nothing of it"),
    ];
    // A word in most messages has no weight at all.
    test.add_messages((0..20).map(|index| message(ONE, format!("other-{index}"), "other")))
        .await;
    test.add_threads(
        conversations.map(|(id, latest_at, ..)| thread(ONE, id, &["INBOX"]).at(latest_at)),
    )
    .await;
    test.add_messages(
        conversations.map(|(id, received_at, subject, body)| Message {
            body_text: Some(body),
            received_at,
            subject,
            ..message(ONE, id, id)
        }),
    )
    .await;

    let found = search(&test, &[ONE], "invo", Vec::new()).await;
    let mut found = ids(&found.threads);
    assert_eq!(found.remove(0), "new-subject");
    found.sort_unstable();
    assert_eq!(found, ["new-body", "old-subject"]);
}

#[tokio::test]
async fn a_search_says_when_there_is_more_than_it_gives() {
    let test = TestDb::open();
    test.add_threads((0..3).map(|index| thread(ONE, format!("t{index}"), &["INBOX"]).at(index)))
        .await;
    let request = |limit| SearchRequest {
        account_ids: accounts(&[ONE]),
        limit: Some(limit),
        ..SearchRequest::default()
    };

    let found = search_threads(&test.db, request(2), NOW).await.unwrap();
    assert_eq!(
        (ids(&found.threads).join(" ").as_str(), found.has_more),
        ("t2 t1", true)
    );
    let found = search_threads(&test.db, request(3), NOW).await.unwrap();
    assert!(!found.has_more);
}

/// An AI model that searches must not be given what the user threw away.
#[tokio::test]
async fn trash_can_be_left_out_of_words_and_of_filters() {
    let test = seeded().await;
    test.add_messages(["starred", "trashed-star"].map(|id| message(ONE, id, id)))
        .await;

    for (text, filters) in [
        ("", vec![filter(SearchField::Is, "starred")]),
        ("", vec![filter(SearchField::From, "example")]),
        ("subject", Vec::new()),
    ] {
        let request = SearchRequest {
            account_ids: accounts(&[ONE]),
            filters,
            text: Some(text.to_owned()),
            ..SearchRequest::default()
        };
        let all = search_threads(&test.db, request.clone(), NOW)
            .await
            .unwrap();
        let kept = SearchRequest {
            except_trash: true,
            ..request
        };
        let kept = search_threads(&test.db, kept, NOW).await.unwrap();

        assert!(ids(&all.threads).contains(&"trashed-star"));
        assert_eq!(ids(&kept.threads), ["starred"]);
    }
}

#[tokio::test]
async fn pattern_characters_in_a_filter_match_only_themselves() {
    let test = TestDb::open();
    test.add_threads(["plain", "percent"].map(|id| thread(ONE, id, &["INBOX"])))
        .await;
    test.add_messages([
        message(ONE, "plain", "plain"),
        Message {
            subject: "100% off_season",
            to: vec!["50%@example.com"],
            ..message(ONE, "percent", "percent")
        },
    ])
    .await;

    for (field, value) in [
        (SearchField::Subject, "%"),
        (SearchField::Subject, "f_s"),
        (SearchField::To, "%"),
    ] {
        let found = search(&test, &[ONE], "", vec![filter(field, value)]).await;
        assert_eq!(ids(&found.threads), ["percent"], "{value}");
    }
}

#[tokio::test]
async fn senders_and_recipients_are_suggested_from_the_accounts_asked_about() {
    let test = TestDb::open();
    test.add_messages([
        Message {
            from: ("Ann@example.com", Some("Ann")),
            to: vec![ONE],
            ..message(ONE, "1", "1")
        },
        Message {
            from: ("ann@example.com", None),
            ..message(ONE, "2", "2")
        },
        Message {
            from: (ONE, None),
            to: vec!["bob@example.com"],
            ..message(ONE, "3", "3")
        },
        Message {
            from: ("carl@example.com", None),
            ..message(TWO, "1", "1")
        },
    ])
    .await;
    let suggest = async |scope: &[&str], role, query: &str| {
        let request = SenderSuggestionRequest {
            account_ids: accounts(scope),
            limit: None,
            query: Some(query.to_owned()),
            role,
        };

        suggest_senders(&test.db, request)
            .await
            .unwrap()
            .into_iter()
            .map(|sender| {
                (
                    sender.address.to_lowercase(),
                    sender.message_count,
                    sender.name,
                )
            })
            .collect::<Vec<_>>()
    };

    assert_eq!(
        suggest(&[ONE], None, "").await,
        [
            ("ann@example.com".to_owned(), 2, Some("Ann".to_owned())),
            (ONE.to_owned(), 1, None),
        ]
    );
    assert_eq!(
        suggest(&[ONE], Some(AddressRole::Recipient), "").await,
        [("bob@example.com".to_owned(), 1, None)]
    );
    assert!(suggest(&[ONE], None, " carl ").await.is_empty());
    assert_eq!(suggest(&[TWO], None, " carl ").await.len(), 1);
}
