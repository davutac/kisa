//! Demo mode without a window: starts the engine on the sample accounts in a temporary folder,
//! does what a user would, and quits. Prints counts and timings, never mail.
//!
//! `cargo run -p kisa-engine --example demo_headless`

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use kisa_contracts::{
    AccountId, AccountSetupService, AppTheme, AttachmentPreviewService, ConfirmDialog, Done,
    IndexStatus, InlineImageRetention, KisaEvent, LabelId, Mailbox, MailboxPlace, NativeProgress,
    NewLabel, OpenFileDialog, SaveFileDialog, SearchRequest, SenderBrand, ShellPort, ThreadId,
    ThreadKey, ThreadListChange, ThreadLoadRequest, ThreadPageRequest, UserFile,
};
use kisa_db::rusqlite::params;
use kisa_db::{Clock, DatabaseKey, Db, DbOptions, Lane, Mode};
use kisa_demo::{Demo, DemoAccount, DemoProfile, placeholder_password};
use kisa_engine::ports::{BrandQuery, Categorizer, Notifier, SenderBrands, SignIns};
use kisa_engine::{Engine, EngineOptions};
use kisa_mail::ids::SystemLabel;
use kisa_mail::session::ImapAuth;
use kisa_mail::store::MailAccount;
use kisa_mail::{Fut, MailError};
use kisa_store::reads::NotificationMessage;
use tokio::sync::mpsc;
use zeroize::Zeroizing;

type Failure = Box<dyn std::error::Error>;

#[tokio::main]
async fn main() -> Result<(), Failure> {
    let began = Instant::now();
    let profile = DemoProfile::enter(|root| Ok(root.join("data")))?;
    let directory = profile.path().join("data");
    std::fs::create_dir_all(&directory)?;
    let ended = run(directory, began).await;
    let path = profile.path().to_owned();
    profile.remove();
    println!("temporary folder removed: {}", !path.exists());

    ended
}

async fn run(directory: PathBuf, began: Instant) -> Result<(), Failure> {
    let clock: Clock = Arc::new(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |now| i64::try_from(now.as_millis()).unwrap_or(i64::MAX))
    });
    let demo = Demo::start(clock());
    // A key for a database that is gone with the folder.
    let db = Db::open(
        DbOptions {
            clock: Arc::clone(&clock),
            mode: Mode::Threads,
            path: directory.join("mail.sqlite"),
        },
        DatabaseKey::from_bytes(&[1; 32])?,
    )?;

    for account in &demo.accounts {
        connect(&db, account).await?;
    }

    let (events, mut heard) = mpsc::unbounded_channel();
    let engine = Engine::new(EngineOptions {
        brands: Arc::new(Nobody),
        categorizer: Arc::new(Nobody),
        clock,
        connector: Arc::new(demo.servers.clone()),
        db: db.clone(),
        events: Arc::new(move |event| {
            let _ = events.send(event);
        }),
        inline_image_retention: Arc::new(InlineImageRetention::default),
        notifier: Arc::new(Nobody),
        shell: Arc::new(Nobody),
        sign_ins: Arc::new(Nobody),
    });
    let accounts: Vec<AccountId> = demo
        .accounts
        .iter()
        .map(|demo| demo.account.account_id.clone())
        .collect();
    report("opened", began, &format!("{} accounts", accounts.len()));

    let step = Instant::now();
    engine.start().await;
    let indexed = wait_until_indexed(&mut heard, accounts.len()).await;
    report("synced", step, &format!("{indexed} messages"));

    let step = Instant::now();
    let inbox = list(&engine, &accounts, Mailbox::Inbox.into()).await?;
    report("listed", step, &format!("{} in the Inbox", inbox.len()));

    let step = Instant::now();
    let found = engine
        .search(SearchRequest {
            account_ids: accounts.clone(),
            filters: Vec::new(),
            limit: None,
            text: Some("the".to_owned()),
        })
        .await?;
    report(
        "searched",
        step,
        &format!("{} conversations", found.threads.len()),
    );

    let key = inbox.first().ok_or("the sample has an Inbox")?.clone();
    let step = Instant::now();
    let thread = engine
        .load_thread(ThreadLoadRequest {
            key: key.clone(),
            cached_only: false,
        })
        .await?;
    report(
        "opened one",
        step,
        &format!("{} messages", thread.messages.len()),
    );

    for (what, applied) in [("archived", false), ("undone", true)] {
        let step = Instant::now();
        engine
            .set_thread_label(&key, SystemLabel::Inbox.into(), applied)
            .await?;
        let left = list(&engine, &accounts, Mailbox::Inbox.into()).await?;
        report(what, step, &format!("{} in the Inbox", left.len()));
    }

    let step = Instant::now();
    let label: LabelId = engine
        .create_label(NewLabel {
            account_id: key.account_id.clone(),
            color: None,
            name: "Headless".to_owned(),
        })
        .await?
        .id;
    engine.set_thread_label(&key, label, true).await?;
    let place = MailboxPlace::Label("Headless".to_owned());
    let labelled = list(&engine, &accounts, place).await?;
    report("labelled", step, &format!("{} there", labelled.len()));

    let step = Instant::now();
    engine.stop().await;
    db.close().await?;
    report("shut down", step, "");

    Ok(())
}

fn report(what: &str, since: Instant, counts: &str) {
    let ms = since.elapsed().as_secs_f64() * 1000.0;
    println!("{what:<11} {ms:>8.1} ms  {counts}");
}

/// Waits until every account's index is complete, and gives the number of messages in them.
async fn wait_until_indexed(
    heard: &mut mpsc::UnboundedReceiver<KisaEvent>,
    accounts: usize,
) -> u64 {
    while let Some(event) = heard.recv().await {
        if let KisaEvent::IndexProgressChanged(progress) = event
            && progress.len() == accounts
            && progress
                .iter()
                .all(|account| account.status == IndexStatus::Complete)
        {
            return progress
                .iter()
                .map(|account| account.indexed_messages)
                .sum();
        }
    }

    0
}

async fn list(
    engine: &Engine,
    accounts: &[AccountId],
    mailbox: MailboxPlace,
) -> Result<Vec<ThreadKey>, Failure> {
    let page = engine
        .thread_page(ThreadPageRequest {
            account_ids: accounts.to_vec(),
            cursor: None,
            mailbox: Some(mailbox),
            unread_only: false,
        })
        .await?;

    Ok(page
        .threads
        .into_iter()
        .map(|thread| ThreadKey {
            account_id: thread.account_id,
            thread_id: thread.thread_id,
        })
        .collect())
}

async fn connect(db: &Db, demo: &DemoAccount) -> Result<(), Failure> {
    let account = demo.account.clone();
    db.write(
        Lane::Foreground,
        "Could not add the account",
        move |transaction, _| {
            transaction.execute(
                "INSERT INTO mail_accounts (account_id, created_at, credentials, dialect, email,
                   imap_host, imap_port, imap_security, provider, smtp_host, smtp_port,
                   smtp_security, sort_order, updated_at, username)
                 VALUES (?1, 0, X'00', ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 0, 0, ?11)",
                params![
                    account.account_id.as_str(),
                    account.dialect.as_str(),
                    account.email,
                    account.imap.host,
                    account.imap.port,
                    account.imap.security.as_str(),
                    account.provider.as_str(),
                    account.smtp.host,
                    account.smtp.port,
                    account.smtp.security.as_str(),
                    account.username,
                ],
            )
        },
    )
    .await?;

    Ok(())
}

/// The rest of the app, which is not there.
struct Nobody;

impl SignIns for Nobody {
    fn resolve<'a>(&'a self, account: &'a MailAccount) -> Fut<'a, Result<ImapAuth, MailError>> {
        Box::pin(async move {
            Ok(ImapAuth::Password {
                user: account.username.clone(),
                password: placeholder_password(),
            })
        })
    }

    fn refused<'a>(&'a self, _: &'a AccountId, _: &'a ImapAuth) -> Fut<'a, ()> {
        Box::pin(async {})
    }
}

impl Notifier for Nobody {
    fn is_supported(&self) -> bool {
        false
    }

    fn show<'a>(&'a self, _: &'a Engine, _: Vec<NotificationMessage>) -> Fut<'a, ()> {
        Box::pin(async {})
    }

    fn lists_changed(&self, _: &[ThreadListChange]) {}
}

impl SenderBrands for Nobody {
    fn find<'a>(&'a self, _: BrandQuery<'a>) -> Fut<'a, Option<SenderBrand>> {
        Box::pin(async { None })
    }
}

impl Categorizer for Nobody {
    fn is_enabled<'a>(&'a self, _: &'a AccountId) -> Fut<'a, bool> {
        Box::pin(async { false })
    }

    fn new_threads(&self, _: &AccountId, _: Vec<ThreadId>) {}
}

const NO_DESKTOP: &str = "there is no desktop here";

impl ShellPort for Nobody {
    fn set_unread_badge(&self, _: u32) {}

    fn copy_text(&self, _: Zeroizing<String>, done: Done<()>) {
        done(Err(NO_DESKTOP.into()));
    }

    fn open_thread_window(&self, _: ThreadKey, done: Done<()>) {
        done(Err(NO_DESKTOP.into()));
    }

    fn open_attachment_preview(
        &self,
        _: String,
        _: Arc<dyn AttachmentPreviewService>,
        done: Done<()>,
    ) {
        done(Err(NO_DESKTOP.into()));
    }

    fn open_account_setup(&self, _: Arc<dyn AccountSetupService>, done: Done<()>) {
        done(Err(NO_DESKTOP.into()));
    }

    fn focus_account_setup(&self) {}
    fn close_account_setup(&self) {}
    fn focus_main_window(&self) {}

    fn is_main_window_visible(&self) -> bool {
        false
    }

    fn set_index_progress(&self, _: NativeProgress) {}
    fn set_tray(&self, _: bool) {}
    fn set_theme(&self, _: AppTheme) {}

    fn open_external(&self, _: &str) -> bool {
        false
    }

    fn choose_save_path(&self, _: SaveFileDialog, done: Done<Option<PathBuf>>) {
        done(Ok(None));
    }

    fn choose_file(&self, _: OpenFileDialog, done: Done<Option<UserFile>>) {
        done(Ok(None));
    }

    fn confirm(&self, _: ConfirmDialog, done: Done<bool>) {
        done(Ok(false));
    }

    fn show_startup_notice(&self, _: &str, _: &str) {}
    fn relaunch(&self) {}
    fn quit(&self) {}
}
