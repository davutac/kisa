//! Saved drafts: none lost, none mixed up between accounts, one for each conversation.
#![allow(clippy::unwrap_used)]

#[path = "../read_side/support.rs"]
#[allow(dead_code, reason = "shared with the read tests, which use all of it")]
mod support;

use std::num::NonZeroU32;

use kisa_contracts::{
    ContentId, DraftDiscard, DraftId, DraftInput, DraftKind, EmailSignature, HtmlAndText,
    MessageId, SignatureAssetId, SignatureImage, SignatureImageFrame, SignatureImageSize,
    SignatureSnapshot, StructuredSignature,
};
use kisa_db::rusqlite::ToSql;
use kisa_db::{Lane, StoreErrorReason};
use kisa_store::drafts::{
    DraftErrorReason, StoredDraft, StoredDraftAttachment, all_draft_attachments, discard_draft,
    forget_account_drafts, list_stashed_drafts, load_draft, load_thread_draft, save_draft,
};
use support::{NOW, ONE, TWO, TestDb, account, accounts, key};

fn new_draft(id: &str, account_id: Option<&str>) -> DraftInput {
    DraftInput {
        account_id: account_id.map(account),
        attachments: Vec::new(),
        bcc: Vec::new(),
        body: HtmlAndText {
            html: "<p>Hello</p>".to_owned(),
            text: "Hello".to_owned(),
        },
        cc: Vec::new(),
        id: DraftId::new(id).unwrap(),
        kind: DraftKind::New,
        message_id: None,
        signature: None,
        signature_removed: false,
        subject: "Hello".to_owned(),
        thread_id: None,
        to: vec!["friend@example.com".to_owned()],
    }
}

fn reply(id: &str, account_id: &str, thread_id: &str) -> DraftInput {
    DraftInput {
        kind: DraftKind::Reply,
        message_id: Some(MessageId::new("message").unwrap()),
        thread_id: Some(key(account_id, thread_id).thread_id),
        ..new_draft(id, Some(account_id))
    }
}

fn signature(account_id: &str, image: Option<&str>) -> SignatureSnapshot {
    SignatureSnapshot {
        account_id: account(account_id),
        html: "<p>Best,<br>Davut</p>".to_owned(),
        image_asset_id: image.map(|id| SignatureAssetId::new(id).unwrap()),
        image_content_id: image
            .map(|id| ContentId::new(format!("{id}@signature.kisa.email")).unwrap()),
        text: "-- \nBest,\nDavut".to_owned(),
    }
}

fn attachment(id: &str) -> StoredDraftAttachment {
    StoredDraftAttachment {
        birthtime_ms: 1.0,
        content_id: None,
        device: "1".to_owned(),
        filename: "notes.txt".to_owned(),
        id: id.to_owned(),
        inode: "2".to_owned(),
        is_app_owned: true,
        media_type: "text/plain".to_owned(),
        mtime_ms: 1.5,
        path: "/validated/notes.txt".to_owned(),
        size: 5,
    }
}

fn discard(account_id: Option<&str>, id: &str) -> DraftDiscard {
    DraftDiscard {
        account_id: account_id.map(account),
        draft_id: DraftId::new(id).unwrap(),
        preserve_attachments: false,
    }
}

fn ids(drafts: &[StoredDraft]) -> Vec<&str> {
    drafts.iter().map(|draft| draft.id.as_str()).collect()
}

async fn with_accounts() -> TestDb {
    let test = TestDb::open();
    test.add_account(ONE).await;
    test.add_account(TWO).await;

    test
}

async fn thread_draft(test: &TestDb, account_id: &str) -> Option<String> {
    load_thread_draft(&test.db, &key(account_id, "thread"))
        .await
        .unwrap()
        .map(|draft| draft.id.as_str().to_owned())
}

#[tokio::test]
async fn stashes_are_those_of_the_accounts_and_those_of_none() {
    let test = with_accounts().await;
    for draft in [
        new_draft("unassigned", None),
        new_draft("one", Some(ONE)),
        new_draft("two", Some(TWO)),
        reply("reply", ONE, "thread"),
    ] {
        save_draft(&test.db, &draft, Vec::new()).await.unwrap();
    }
    let stashed = async |scope: &[&str]| {
        let drafts = list_stashed_drafts(&test.db, &accounts(scope))
            .await
            .unwrap();
        let mut ids: Vec<String> = ids(&drafts).into_iter().map(str::to_owned).collect();
        ids.sort();

        ids
    };

    assert_eq!(stashed(&[]).await, ["unassigned"]);
    assert_eq!(stashed(&[ONE]).await, ["one", "unassigned"]);
    assert_eq!(stashed(&[ONE, TWO]).await, ["one", "two", "unassigned"]);
}

#[tokio::test]
async fn a_draft_comes_back_as_it_was_written() {
    let test = with_accounts().await;
    let mut draft = DraftInput {
        bcc: vec!["blind@example.com".to_owned()],
        cc: vec!["Copy <copy@example.com>".to_owned()],
        signature: Some(signature(ONE, Some("asset-1"))),
        ..new_draft("draft", Some(ONE))
    };
    let attached = vec![attachment("a"), attachment("b")];
    let saved = save_draft(&test.db, &draft, attached.clone())
        .await
        .unwrap();
    let load = async || {
        load_draft(&test.db, &account(ONE), &DraftId::new("draft").unwrap())
            .await
            .unwrap()
            .unwrap()
    };

    let stored = load().await;
    assert_eq!((saved.created_at, saved.updated_at), (NOW, NOW));
    assert_eq!(
        stored.attachments,
        attached.iter().cloned().map(Some).collect::<Vec<_>>()
    );
    assert_eq!(stored.into_draft(Vec::new()).input, draft);

    draft.signature = None;
    draft.signature_removed = true;
    let saved = save_draft(&test.db, &draft, vec![attachment("b")])
        .await
        .unwrap();
    // What it no longer attaches can be cleaned up.
    assert_eq!(saved.previous_attachments, attached);
    assert_eq!(load().await.into_draft(Vec::new()).input, draft);
}

#[tokio::test]
async fn a_draft_that_does_not_hold_together_is_refused() {
    let test = with_accounts().await;
    let signed = |signature, signature_removed| DraftInput {
        signature: Some(signature),
        signature_removed,
        ..new_draft("draft", Some(ONE))
    };
    let blank = SignatureSnapshot {
        html: " ".to_owned(),
        text: "\n".to_owned(),
        ..signature(ONE, None)
    };
    let cases = [
        (
            new_draft("draft", Some("missing@example.com")),
            DraftErrorReason::UnknownAccount,
        ),
        (
            DraftInput {
                kind: DraftKind::New,
                ..reply("draft", ONE, "thread")
            },
            DraftErrorReason::InvalidContext,
        ),
        (
            DraftInput {
                account_id: None,
                ..reply("draft", ONE, "thread")
            },
            DraftErrorReason::InvalidContext,
        ),
        (
            signed(signature(TWO, None), false),
            DraftErrorReason::InvalidContext,
        ),
        (
            signed(signature(ONE, None), true),
            DraftErrorReason::InvalidContext,
        ),
        (signed(blank, false), DraftErrorReason::InvalidContext),
    ];

    for (draft, reason) in cases {
        let error = save_draft(&test.db, &draft, Vec::new()).await.unwrap_err();

        assert_eq!(error.reason, reason);
        assert_eq!(error.to_string(), "Could not save draft");
    }

    let everywhere = accounts(&[ONE, TWO, "missing@example.com"]);
    let stashed = list_stashed_drafts(&test.db, &everywhere).await.unwrap();
    assert!(stashed.is_empty());
}

#[tokio::test]
async fn a_scheduled_message_is_neither_changed_nor_discarded_as_a_draft() {
    let test = with_accounts().await;
    let draft = new_draft("scheduled", Some(ONE));
    save_draft(&test.db, &draft, Vec::new()).await.unwrap();
    test.execute(
        "INSERT INTO scheduled_messages (attempt_count, created_at, draft_id, next_attempt_at,
           revision, rfc_message_id, scheduled_at, status, updated_at)
         VALUES (0, 1, 'scheduled', 2, 1, '<stable@scheduled.kisa.invalid>', 2, 'scheduled', 1)",
        [],
    )
    .await;
    let edited = DraftInput {
        subject: "Bypass".to_owned(),
        ..draft
    };

    let error = save_draft(&test.db, &edited, Vec::new()).await.unwrap_err();
    assert_eq!(error.reason, DraftErrorReason::Scheduled);
    let error = discard_draft(&test.db, &discard(Some(ONE), "scheduled"))
        .await
        .unwrap_err();
    assert_eq!(error.reason, DraftErrorReason::Scheduled);
    assert_eq!(error.to_string(), "Could not discard draft");

    let kept = load_draft(&test.db, &account(ONE), &edited.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(kept.subject, "Hello");
    assert!(
        list_stashed_drafts(&test.db, &accounts(&[ONE]))
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn a_conversation_keeps_one_draft_and_each_account_its_own() {
    let test = with_accounts().await;
    let other = reply("other", TWO, "thread");
    save_draft(&test.db, &other, Vec::new()).await.unwrap();
    let first = reply("first", ONE, "thread");
    let saved = save_draft(&test.db, &first, vec![attachment("a")])
        .await
        .unwrap();
    assert_eq!(saved.replaced_draft_id, None);

    let replacement = DraftInput {
        kind: DraftKind::Forward,
        ..reply("second", ONE, "thread")
    };
    let saved = save_draft(&test.db, &replacement, Vec::new())
        .await
        .unwrap();
    assert_eq!(
        saved.replaced_draft_id,
        Some(DraftId::new("first").unwrap())
    );
    assert_eq!(saved.previous_attachments, [attachment("a")]);
    assert_eq!(thread_draft(&test, ONE).await.as_deref(), Some("second"));

    // Saved again, it replaces nothing but itself.
    let saved = save_draft(&test.db, &replacement, Vec::new())
        .await
        .unwrap();
    assert_eq!(saved.replaced_draft_id, None);

    let removed = discard_draft(&test.db, &discard(Some(TWO), "second")).await;
    assert_eq!(removed.unwrap(), None);
    assert_eq!(
        discard_draft(&test.db, &discard(None, "second")).await,
        Ok(None)
    );
    assert_eq!(thread_draft(&test, ONE).await.as_deref(), Some("second"));

    let removed = discard_draft(&test.db, &discard(Some(ONE), "second")).await;
    assert_eq!(
        removed.unwrap().unwrap().thread_id,
        Some(key(ONE, "thread").thread_id)
    );
    assert_eq!(thread_draft(&test, ONE).await, None);
    assert_eq!(thread_draft(&test, TWO).await.as_deref(), Some("other"));
}

#[tokio::test]
async fn a_disconnected_account_takes_only_its_own_drafts() {
    let test = with_accounts().await;
    for (id, account_id) in [("one", Some(ONE)), ("two", Some(TWO)), ("none", None)] {
        save_draft(&test.db, &new_draft(id, account_id), vec![attachment(id)])
            .await
            .unwrap();
    }

    let removed = forget_account_drafts(&test.db, &account(ONE))
        .await
        .unwrap();
    assert_eq!(removed, [attachment("one")]);
    let mut kept: Vec<String> = all_draft_attachments(&test.db)
        .await
        .unwrap()
        .into_iter()
        .map(|attachment| attachment.id)
        .collect();
    kept.sort();
    assert_eq!(kept, ["none", "two"]);
}

#[tokio::test]
async fn drafts_outlive_a_restart_and_the_database_itself_allows_one_for_a_conversation() {
    let mut test = with_accounts().await;
    for draft in [
        reply("one", ONE, "thread"),
        reply("two", TWO, "thread"),
        new_draft("new", None),
    ] {
        save_draft(&test.db, &draft, Vec::new()).await.unwrap();
    }

    test.restart().await;

    assert_eq!(thread_draft(&test, ONE).await.as_deref(), Some("one"));
    assert_eq!(thread_draft(&test, TWO).await.as_deref(), Some("two"));
    let stashed = list_stashed_drafts(&test.db, &[]).await.unwrap();
    assert_eq!(ids(&stashed), ["new"]);

    let second = test
        .db
        .write(Lane::Foreground, "Could not add", |write, _| {
            write.execute(
                "INSERT INTO mail_drafts
             SELECT account_email, attachments, bcc, body_html, body_text, cc, created_at, 'other',
               kind, message_id, subject, thread_id, \"to\", updated_at, signature_removed,
               signature_snapshot
             FROM mail_drafts WHERE id = 'one'",
                [],
            )
        });
    // SQLITE_CONSTRAINT_UNIQUE
    assert_eq!(
        second.await.unwrap_err().reason,
        StoreErrorReason::Sqlite(2067)
    );
}

/// Files are deleted by what a draft is known to attach, so a list that cannot all be read names
/// none, while the draft still shows every entry.
#[tokio::test]
async fn an_unreadable_attachment_is_shown_and_deletes_nothing() {
    let test = with_accounts().await;
    save_draft(
        &test.db,
        &new_draft("draft", Some(ONE)),
        vec![attachment("a")],
    )
    .await
    .unwrap();
    test.execute(
        "UPDATE mail_drafts SET attachments = json_insert(attachments, '$[#]', json('{\"id\":1}'))",
        [],
    )
    .await;

    let drafts = list_stashed_drafts(&test.db, &accounts(&[ONE]))
        .await
        .unwrap();
    assert_eq!(drafts[0].attachments, [Some(attachment("a")), None]);
    assert!(all_draft_attachments(&test.db).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_signature_image_lasts_as_long_as_a_draft_or_the_setting_uses_it() {
    let test = with_accounts().await;
    for (id, owner) in [
        ("draft-image", ONE),
        ("current-image", ONE),
        ("unused-image", ONE),
        ("their-image", TWO),
    ] {
        let params: [Box<dyn ToSql + Send>; 2] = [Box::new(id), Box::new(owner)];
        test.execute(
            "INSERT INTO signature_images (id, account_email, content_id, created_at, filename, height,
               media_type, rendered_data, size, source_data, width)
             VALUES (?1, ?2, ?1, 0, 'logo.png', 1, 'image/png', x'00', 1, x'00', 1)",
            params,
        )
        .await;
    }
    let current = EmailSignature::Structured(StructuredSignature {
        image: Some(SignatureImage {
            alt: String::new(),
            asset_id: SignatureAssetId::new("current-image").unwrap(),
            content_id: ContentId::new("current-image@signature.kisa.email").unwrap(),
            frame: SignatureImageFrame::ALL[0],
            height: NonZeroU32::MIN,
            href: None,
            size: SignatureImageSize::ALL[0],
            width: NonZeroU32::MIN,
        }),
        ..StructuredSignature::default()
    });
    let settings = serde_json::to_string(&current).unwrap();
    let params: [Box<dyn ToSql + Send>; 1] = [Box::new(settings)];
    test.execute(
        "INSERT INTO account_settings (account_email, email_signature, updated_at)
         VALUES ('one@example.com', ?1, 0)",
        params,
    )
    .await;
    let images = async || {
        test.db
            .read("Could not read back", |connection| {
                connection
                    .prepare("SELECT id FROM signature_images ORDER BY id")?
                    .query_map([], |row| row.get(0))?
                    .collect::<Result<Vec<String>, _>>()
            })
            .await
            .unwrap()
    };
    let mut first = DraftInput {
        signature: Some(signature(ONE, Some("draft-image"))),
        ..new_draft("first", Some(ONE))
    };
    let second = DraftInput {
        id: DraftId::new("second").unwrap(),
        ..first.clone()
    };
    save_draft(&test.db, &first, Vec::new()).await.unwrap();
    save_draft(&test.db, &second, Vec::new()).await.unwrap();
    assert_eq!(images().await.len(), 4);

    first.signature = None;
    save_draft(&test.db, &first, Vec::new()).await.unwrap();
    assert_eq!(
        images().await,
        ["current-image", "draft-image", "their-image"]
    );

    discard_draft(&test.db, &discard(Some(ONE), "second"))
        .await
        .unwrap();
    assert_eq!(images().await, ["current-image", "their-image"]);
}

#[test]
fn an_attachment_is_stored_as_the_typescript_app_stores_it() {
    let stored = r#"{"authorizationVersion":1,"birthtimeMs":1,"device":"1","filename":"notes.txt","id":"a","inode":"2","mediaType":"text/plain","mtimeMs":1.5,"path":"/validated/notes.txt","size":5,"storage":"app-owned"}"#;

    assert_eq!(serde_json::to_string(&attachment("a")).unwrap(), stored);
    for changed in [
        stored.replace("\"authorizationVersion\":1", "\"authorizationVersion\":2"),
        stored.replace("text/plain", "text"),
        stored.replace("\"size\":5", "\"size\":-5"),
        stored.replace("\"inode\":\"2\"", "\"inode\":\"\""),
    ] {
        assert!(serde_json::from_str::<StoredDraftAttachment>(&changed).is_err());
    }
}
