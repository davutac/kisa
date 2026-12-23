//! What the cache keeps of a body, and that clearing an account leaves nothing of it.

use std::collections::BTreeMap;
use std::io::Read;

use kisa_db::rusqlite::types::Value;
use kisa_mail::session::BodyStructureNode;
use kisa_mail::store::{DialectKind, MailStore};
use kisa_mail::sync::{body_step, skeleton_step, sync_account};
use kisa_store::inline_images::{InlineImage, InlineImagePart, save_inline_images};

use crate::support::database::text;
use crate::support::fake_server::FakeMessage;
use crate::support::harness::{
    ALL_MAIL, Account, account_id, generic_message, gmail_message, message_id, with_text,
};

const PASSED: &str = "mx.google.com; dmarc=pass (p=REJECT) header.from=example.com";

fn authenticated(message: FakeMessage) -> FakeMessage {
    FakeMessage {
        headers: vec![("authentication-results".to_owned(), PASSED.to_owned())],
        ..message
    }
}

fn part(section: &str, mime_type: &str, encoding: &str, size: u64) -> BodyStructureNode {
    BodyStructureNode {
        encoding: Some(encoding.to_owned()),
        mime_type: mime_type.to_owned(),
        part: Some(section.to_owned()),
        size: Some(size),
        ..BodyStructureNode::default()
    }
}

/// HTML with an attached PDF.
fn report(id: &str) -> FakeMessage {
    let attachment = BodyStructureNode {
        disposition: Some("attachment".to_owned()),
        disposition_parameters: BTreeMap::from([("filename".to_owned(), "report.pdf".to_owned())]),
        ..part("2", "application/pdf", "base64", 5000)
    };

    FakeMessage {
        sections: BTreeMap::from([("1".to_owned(), b"PGk+cmVwb3J0PC9pPg==".to_vec())]),
        structure: Some(BodyStructureNode {
            child_nodes: vec![part("1", "text/html", "base64", 20), attachment],
            mime_type: "multipart/mixed".to_owned(),
            ..BodyStructureNode::default()
        }),
        ..gmail_message(id, id)
    }
}

/// The account with these messages and their bodies cached.
async fn cached(mut account: Account, path: &str, messages: Vec<FakeMessage>) -> Account {
    account
        .store
        .database()
        .insert_account(&account_id(), account.dialect);

    for message in messages {
        account.server.deliver(path, message);
    }

    account.sync_fully().await;
    account.bodies().await.expect("bodies download");

    account
}

#[tokio::test]
async fn stores_html_its_searchable_text_and_a_snippet_trusting_gmails_authentication() {
    let messages = vec![authenticated(gmail_message("200", "200"))];
    let account = cached(Account::gmail(), ALL_MAIL, messages).await;
    let database = account.store.database();

    assert_eq!(
        database.row(
            "SELECT body_state, body_text, sender_authenticated, snippet, has_attachments,
               attachments, has_blocked_remote_images, schema_version
             FROM mail_messages"
        ),
        [
            text("ready"),
            text("Hello & welcome ✓"),
            Value::Integer(1),
            text("Hello & welcome ✓"),
            Value::Integer(0),
            text("[]"),
            Value::Integer(0),
            Value::Integer(1),
        ]
    );
    // Gzip, as Node's zlib reads and writes it.
    let stored = database.row("SELECT body_html FROM mail_messages");
    let [Value::Blob(html)] = stored.as_slice() else {
        panic!("HTML is stored as bytes");
    };
    let mut unzipped = String::new();
    flate2::read::GzDecoder::new(html.as_slice())
        .read_to_string(&mut unzipped)
        .expect("a gzip stream");
    assert_eq!(unzipped, "<p>Hello &amp; <b>welcome</b> ✓</p>");
    // Search finds the text derived from the HTML.
    assert_eq!(
        database
            .row("SELECT count(*) FROM mail_messages_fts WHERE mail_messages_fts MATCH 'welcome'"),
        [Value::Integer(1)]
    );
}

#[tokio::test]
async fn lists_attachments_as_the_electron_app_stores_them() {
    let account = cached(Account::gmail(), ALL_MAIL, vec![report("201")]).await;
    let database = account.store.database();
    let stored = r#"{"disposition":"attachment","encoding":"base64","filename":"report.pdf","mediaType":"application/pdf","section":"2","size":5000"#;

    assert_eq!(
        database.row("SELECT body_text, attachments, has_attachments FROM mail_messages"),
        [
            text("report"),
            text(&format!("[{stored}}}]")),
            Value::Integer(1)
        ]
    );
    assert_eq!(
        database.row("SELECT snippet, attachments, has_attachments FROM mail_threads"),
        [
            text("report"),
            text(&format!(r#"[{stored},"messageId":"201"}}]"#)),
            Value::Integer(1)
        ]
    );
    let found = account
        .store
        .find_attachment(&account_id(), &message_id("201"), "2")
        .await
        .expect("a read")
        .expect("the attachment");
    assert_eq!((found.mailbox_path.as_str(), found.uid), (ALL_MAIL, 1));
    assert_eq!(found.encoding.as_deref(), Some("base64"));
}

// Anyone can write this header. Only Gmail's own servers are known to replace it.
#[tokio::test]
async fn never_trusts_a_gmail_authentication_header_on_another_provider() {
    let forged = authenticated(with_text(generic_message("z"), "forged"));
    let account = cached(Account::icloud_without_condstore(), "INBOX", vec![forged]).await;

    assert_eq!(
        account
            .store
            .database()
            .row("SELECT body_text, sender_authenticated FROM mail_messages"),
        [text("forged"), Value::Integer(0)]
    );
}

#[tokio::test]
async fn forgets_everything_cached_for_a_disconnected_account_and_nothing_of_another() {
    const TABLES: [&str; 8] = [
        "SELECT DISTINCT account_id FROM mail_body_codes ORDER BY 1",
        "SELECT DISTINCT account_id FROM mail_inline_images ORDER BY 1",
        "SELECT DISTINCT account_id FROM mail_labels ORDER BY 1",
        "SELECT DISTINCT account_id FROM mail_mailboxes ORDER BY 1",
        "SELECT DISTINCT account_id FROM mail_message_locations ORDER BY 1",
        "SELECT DISTINCT account_id FROM mail_messages ORDER BY 1",
        "SELECT DISTINCT account_id FROM mail_threads ORDER BY 1",
        "SELECT DISTINCT m.account_id FROM mail_messages_fts f
         JOIN mail_messages m ON m.rowid = f.rowid
         WHERE mail_messages_fts MATCH 'login' ORDER BY 1",
    ];
    let code = with_text(gmail_message("300", "300"), "Your login code is 042817.");
    let mut account = cached(Account::gmail(), ALL_MAIL, vec![code]).await;
    let other = kisa_mail::ids::AccountId::new("other@example.com").expect("an address");
    account
        .store
        .database()
        .insert_account(&other, DialectKind::Gmail);
    // The same mail, under the same ids, in another account.
    let mut scope = account.scope();
    scope.account_id = other.clone();
    sync_account(&mut scope).await.expect("a pass");
    while skeleton_step(&mut scope).await.expect("a step").is_some() {}
    body_step(&mut scope, None).await.expect("bodies download");
    let database = account.store.database();

    for id in [&account_id(), &other] {
        let image = InlineImage {
            bytes: vec![0],
            media_type: "image/png".to_owned(),
            part: InlineImagePart {
                message_id: message_id("300"),
                section: "2".to_owned(),
            },
        };
        save_inline_images(&database.db, kisa_db::Lane::Foreground, id, vec![image])
            .await
            .expect("the image is kept");
    }

    for sql in TABLES {
        let both = [[text("other@example.com")], [text("test@example.com")]];
        assert_eq!(database.rows(sql), both, "{sql}");
    }

    account
        .store
        .clear_account(&account_id())
        .await
        .expect("the account is cleared");

    for sql in TABLES {
        assert_eq!(database.rows(sql), [[text("other@example.com")]], "{sql}");
    }

    // Its connection and sign-in are not the cache's.
    assert_eq!(
        database.row("SELECT count(*) FROM mail_accounts"),
        [Value::Integer(2)]
    );
}
