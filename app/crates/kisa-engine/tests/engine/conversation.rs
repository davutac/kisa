use kisa_contracts::{AttachmentId, MailThread, ThreadLoadRequest, TrustedImageSender};
use kisa_demo::MemoryServer;
use kisa_demo::server::{Command, Failure};

use crate::support::mail::{ALL_MAIL, Mail, gmail};
use crate::support::{World, account, key, settle};

const INBOX: &[&str] = &["\\Inbox"];
const LOGO: &str = "iVBORw==";
const RELATED: &str = "multipart/related; boundary=\"logo-parts\"";
const WITH_LOGO: &str = "--logo-parts\r\nContent-Type: text/html; charset=utf-8\r\n\r\n\
    <p>Hi</p><img src=\"cid:logo@example\">\r\n--logo-parts\r\nContent-Type: image/png\r\n\
    Content-Disposition: inline; filename=\"logo.png\"\r\nContent-ID: <logo@example>\r\n\
    Content-Transfer-Encoding: base64\r\n\r\niVBORw==\r\n--logo-parts--\r\n";

fn deliver_logo(server: &MemoryServer) {
    Mail {
        body: WITH_LOGO,
        content_type: RELATED,
        ..Mail::new("950")
    }
    .deliver_to_gmail(server, INBOX);
}

async fn open(world: &World, id: &str, cached_only: bool) -> MailThread {
    let me = account("me@example.com");

    world
        .engine
        .load_thread(ThreadLoadRequest {
            key: key(&me, id),
            cached_only,
        })
        .await
        .expect("it opens")
}

async fn world_with_logo() -> World {
    let me = account("me@example.com");
    let world = World::new([gmail(&me)]);
    deliver_logo(world.server(&me));
    world.engine.start().await;
    world.catch_up().await;

    world
}

fn html(thread: &MailThread) -> &str {
    thread.messages[0]
        .body
        .html
        .as_deref()
        .expect("it has HTML")
}

#[tokio::test(start_paused = true)]
async fn read_from_the_cache_it_owes_inline_images_and_the_read_state() {
    let world = world_with_logo().await;
    let me = account("me@example.com");
    world.server(&me).record_commands();

    let cached = open(&world, "950", true).await;

    assert!(cached.awaits_server);
    assert!(html(&cached).contains("src=\"cid:logo@example\""));
    assert!(world.inbox(&me).await[0].is_unread);
    assert!(world.server(&me).commands().is_empty());
}

#[tokio::test(start_paused = true)]
async fn in_full_it_shows_inline_images_and_is_marked_read_on_the_server() {
    let world = world_with_logo().await;
    let me = account("me@example.com");
    world.server(&me).record_commands();

    let full = open(&world, "950", false).await;

    assert!(!full.awaits_server);
    assert!(html(&full).contains(&format!("src=\"data:image/png;base64,{LOGO}\"")));
    assert!(full.messages[0].attachments.is_empty());
    // Nobody waits for the server to be told that it was read.
    settle().await;
    assert!(!world.inbox(&me).await[0].is_unread);
    assert_eq!(world.app.shell.badge(), 0);
    assert!(world.server(&me).commands().iter().any(|command| matches!(
        command,
        Command::SetFlags { path, flags, .. } if path == ALL_MAIL && *flags == ["\\Seen"]
    )));
}

#[tokio::test(start_paused = true)]
async fn offline_it_shows_what_is_kept_and_stays_unread() {
    let world = world_with_logo().await;
    let me = account("me@example.com");
    let server = world.server(&me);
    server.drop_connections();
    server.fail_commands(|_| Some(Failure::Dropped));

    let full = open(&world, "950", false).await;
    assert!(html(&full).contains("cid:logo@example"));
    assert_eq!(full.messages[0].attachments.len(), 1);
    assert!(world.inbox(&me).await[0].is_unread);

    // Opened once with the server there, the image needs no server again.
    server.clear_hooks();
    open(&world, "950", false).await;
    server.drop_connections();
    server.fail_commands(|_| Some(Failure::Dropped));
    let kept = open(&world, "950", true).await;
    assert!(!kept.awaits_server);
    assert!(html(&kept).contains("data:image/png"));
}

/// The user has only come near it, and may never open it.
#[tokio::test(start_paused = true)]
async fn peeked_at_it_stays_unread_and_no_server_hears_of_it() {
    let world = world_with_logo().await;
    let me = account("me@example.com");
    let sender = TrustedImageSender {
        account_id: me.clone(),
        sender_email: "ann@example.org".to_owned(),
    };
    let trusted = world.engine.trust_image_sender(&sender).await;
    trusted.expect("it is saved");
    let server = world.server(&me);
    server.record_commands();

    let peeked = world.engine.peek_thread(key(&me, "950")).await;

    let peeked = peeked.expect("it is read").expect("its text is cached");
    assert!(peeked.awaits_server);
    assert!(html(&peeked).contains("src=\"cid:logo@example\""));
    assert!(world.inbox(&me).await[0].is_unread);
    assert!(server.commands().is_empty());
    let asked = world.app.brands.asked.lock().expect("no panic");
    assert!(asked.iter().all(|(_, may_contact)| !may_contact));
}

#[tokio::test(start_paused = true)]
async fn peeked_at_before_its_text_is_there_it_downloads_nothing() {
    let me = account("me@example.com");
    let world = World::synced([gmail(&me)]).await;
    let server = world.server(&me);
    Mail::new("1").deliver_to_gmail(server, INBOX);
    // The background gets as far as the text, and no further.
    let mut background = server.hold_commands(
        |command| matches!(command, Command::Fetch { fields, .. } if !fields.sections.is_empty()),
    );
    world
        .engine
        .request_sync(None, kisa_engine::SyncSource::Automatic);
    background.reached_by(1).await;
    server.record_commands();

    let peeked = world.engine.peek_thread(key(&me, "1")).await;

    assert!(peeked.expect("it is read").is_none());
    assert!(server.commands().is_empty());
    background.release();
}

/// A conversation opened before the background has its text does not wait for the background.
#[tokio::test(start_paused = true)]
async fn it_downloads_its_text_ahead_of_background_work_on_another_connection() {
    let me = account("me@example.com");
    let world = World::synced([gmail(&me)]).await;
    let server = world.server(&me);
    Mail {
        body: "<p>The long text</p>",
        flags: &["\\Seen"],
        ..Mail::new("1")
    }
    .deliver_to_gmail(server, INBOX);
    // Holds the background's first fetch of text, and none after it.
    let mut is_first = true;
    let mut background = server.hold_commands(move |command| {
        let is_text =
            matches!(command, Command::Fetch { fields, .. } if !fields.sections.is_empty());

        is_text && std::mem::take(&mut is_first)
    });
    world
        .engine
        .request_sync(None, kisa_engine::SyncSource::Automatic);
    background.reached_by(1).await;

    let opened = open(&world, "1", false).await;

    assert!(html(&opened).contains("The long text"));
    background.release();
}

/// A logo is fetched from the sender's own servers, which tells them that the mail was opened.
#[tokio::test(start_paused = true)]
async fn a_senders_servers_are_contacted_for_a_logo_only_with_the_users_trust() {
    let me = account("me@example.com");
    let other = account("other@example.com");
    let world = World::new([gmail(&me), gmail(&other)]);
    let authenticated = "Authentication-Results: mx.google.com; dkim=pass header.i=@example.org; \
                         spf=pass smtp.mailfrom=ann@example.org; dmarc=pass header.from=example.org";
    let deliver = |id, headers: &[&str]| {
        Mail {
            headers,
            ..Mail::new(id)
        }
        .deliver_to_gmail(world.server(&me), INBOX);
    };
    deliver("1", &[authenticated]);
    // Anyone can write Ann's address.
    deliver("2", &[]);
    world.engine.start().await;
    world.catch_up().await;
    let trust = |account_id| TrustedImageSender {
        account_id,
        sender_email: "ann@example.org".to_owned(),
    };
    let asked = || std::mem::take(&mut *world.app.brands.asked.lock().expect("no panic"));
    let ann = "ann@example.org".to_owned();

    // Trust given in another account is none in this one.
    world
        .engine
        .trust_image_sender(&trust(other.clone()))
        .await
        .expect("it is saved");
    open(&world, "1", true).await;
    assert_eq!(asked(), [(ann.clone(), false)]);

    world
        .engine
        .trust_image_sender(&trust(me.clone()))
        .await
        .expect("it is saved");
    open(&world, "1", true).await;
    open(&world, "2", true).await;
    assert_eq!(asked(), [(ann.clone(), true), (ann, false)]);
}

#[tokio::test(start_paused = true)]
async fn an_attachment_is_downloaded_and_its_failure_does_not_give_another_file() {
    let world = world_with_logo().await;
    let me = account("me@example.com");
    let thread = open(&world, "950", true).await;
    let attachment = thread.messages[0].attachments[0].clone();
    let section = attachment
        .attachment_id
        .as_ref()
        .map(AttachmentId::as_str)
        .expect("it can be fetched")
        .to_owned();
    let load = || {
        world
            .engine
            .load_attachment(&me, attachment.message_id.clone(), section.clone())
    };

    let loaded = load().await.expect("it loads");
    assert_eq!(loaded.bytes, [0x89, 0x50, 0x4e, 0x47]);

    // Its mailbox was rebuilt, so the number it was cached under may be another message's. The
    // refusal asks for the sync that finds its new one.
    world.server(&me).reset_uid_validity(ALL_MAIL);
    assert!(load().await.is_err());
    settle().await;
    world.catch_up().await;
    assert_eq!(load().await.expect("it loads").bytes, loaded.bytes);
}
