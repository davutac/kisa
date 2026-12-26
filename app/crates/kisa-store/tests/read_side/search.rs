//! Search over the local index.

use kisa_contracts::{
    SearchField, SearchFilter, SearchRequest, SearchResults, SenderSuggestionRequest,
};
use kisa_store::search::{search_threads, suggest_senders};

use crate::support::{
    Message, NOW, ONE, TWO, TestDb, Thread, accounts, ids, message, names, thread,
};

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
async fn senders_are_suggested_from_the_accounts_asked_about() {
    let test = TestDb::open();
    test.add_messages([
        Message {
            from: ("Ann@example.com", Some("Ann")),
            to: vec![ONE],
            ..message(ONE, "1", "1")
        },
        Message {
            from: ("carl@example.com", None),
            ..message(TWO, "1", "1")
        },
    ])
    .await;
    let suggest = async |scope: &[&str], query: &str| {
        let request = SenderSuggestionRequest {
            account_ids: accounts(scope),
            limit: None,
            query: Some(query.to_owned()),
            role: None,
        };

        suggest_senders(&test.db, request).await.unwrap()
    };

    assert!(suggest(&[ONE], " carl ").await.is_empty());
    assert_eq!(suggest(&[TWO], " carl ").await.len(), 1);
}
