//! Everything that needs the open database: starting it, in order, and taking it down again.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use futures::future::{join, join3, join4};
use kisa_accounts::{
    AccountSetups, AccountSetupsParts, AccountSignIns, Accounts, AccountsParts, MicrosoftClientId,
    MicrosoftOauth, add_sample_account,
};
use kisa_ai::{AiHost, AiOptions, AiService, ToolEnvironment};
use kisa_contracts::{EventSink, Sealer, ShellPort, StartupReply, fallback};
use kisa_db::{
    Clock, DatabaseError, DatabaseKey, Db, DbOptions, StoreError, database_path, system_clock,
};
use kisa_demo::{DemoAccount, placeholder_password};
use kisa_electron::SharedMailbox;
use kisa_engine::ports::{SenderBrands, SignIns};
use kisa_engine::{Engine, EngineOptions};
use kisa_import::{DatabaseImport, DatabaseImportOptions};
use kisa_mail::session::ImapConnector;
use kisa_mail::smtp::{SmtpSignIn, SmtpTransport};
use kisa_net::HttpsClient;
use kisa_secrets::{Vault, database_key};
use kisa_send::attachments::{OutgoingAttachments, OwnedAttachments};
use kisa_send::drafts::Drafts;
use kisa_send::mail_send::{MailSender, ScheduledSender};
use kisa_send::scheduled::ScheduledMail;
use kisa_settings::{
    AccountSettingsService, AppSettingsFile, TemplateService, WritingStyleService,
};
use tokio::runtime::Handle;
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};
use tokio_util::sync::CancellationToken;

use crate::adapters::{Categorization, MailForAi, Owners, StoredSignIns};
use crate::attachments::Attachments;
use crate::brands::{BrandSource, Brands};
use crate::notifications::{Notifications, NotificationsMail};
use crate::windows::Windows;

/// The first page of the mailbox goes before this scan of every message.
const WARM_AFTER: Duration = Duration::from_secs(1);
/// Quitting waits this long for what the user did last to be on disk. That takes a moment, but nothing
/// brings it back if it is cut off.
const STORING: Duration = Duration::from_secs(60);
/// Quitting waits this long for each of its steps.
const STEP: Duration = Duration::from_secs(10);
/// And this long for changes to mail that servers have not answered. They are on disk, so the next
/// start makes them.
const LAST_CHANGES: Duration = Duration::from_secs(3);

/// How this launch of Kisa reaches the world.
pub struct World {
    pub app_version: String,
    /// Where logos that domains publish come from.
    pub brands: Arc<dyn BrandSource>,
    /// Demo mode's accounts, which `imap` and `smtp` then serve from memory. `None` otherwise.
    pub demo_accounts: Option<Vec<DemoAccount>>,
    pub https: HttpsClient,
    pub imap: Arc<dyn ImapConnector>,
    pub is_development: bool,
    pub is_online: Arc<dyn Fn() -> bool + Send + Sync>,
    /// What opens the secrets in `user_data`.
    pub vault: Arc<dyn Vault>,
    pub microsoft: Option<MicrosoftClientId>,
    pub smtp: Arc<dyn SmtpTransport>,
    pub smtp_sign_in: Arc<dyn SmtpSignIn>,
    /// Set when `user_data` is the Electron app's folder.
    pub shared_mailbox: Option<Arc<SharedMailbox>>,
    /// The folder of the mailbox and its settings.
    pub user_data: PathBuf,
}

pub struct Running {
    pub account_settings: Arc<AccountSettingsService>,
    pub accounts: Arc<Accounts>,
    pub ai: Arc<AiService>,
    pub attachments: Attachments,
    pub db: Db,
    pub drafts: Arc<Drafts>,
    pub engine: Engine,
    pub import: DatabaseImport,
    /// For exporting it.
    pub key: DatabaseKey,
    pub outgoing: Arc<OutgoingAttachments>,
    pub scheduled: Arc<ScheduledMail>,
    pub setups: AccountSetups,
    pub templates: Arc<TemplateService>,
    pub writing_styles: Arc<WritingStyleService>,
    background: Mutex<Vec<JoinHandle<()>>>,
    stop: CancellationToken,
}

/// What a start needs that is there before it.
pub struct Before {
    pub app_settings: Arc<AppSettingsFile>,
    pub events: Arc<dyn EventSink>,
    pub notifications: Notifications,
    pub shell: Arc<dyn ShellPort>,
    pub windows: Arc<Windows>,
    pub world: World,
}

pub struct StartFailure {
    message: String,
    reason: Option<String>,
    tag: Option<&'static str>,
}

impl From<StartFailure> for StartupReply {
    fn from(failure: StartFailure) -> Self {
        Self::Failed {
            message: failure.message,
            reason: failure.reason,
            tag: failure.tag.map(str::to_owned),
        }
    }
}

impl StartFailure {
    /// `message` is one of Kisa's own sentences.
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            reason: None,
            tag: None,
        }
    }
}

impl From<DatabaseError> for StartFailure {
    fn from(error: DatabaseError) -> Self {
        // What SQLite said is for the log only.
        tracing::error!(reason = %error.reason, "the database did not open");

        Self {
            message: fallback::START_APP.to_owned(),
            reason: Some(error.reason.to_string()),
            tag: Some("DatabaseError"),
        }
    }
}

struct Opened {
    db: Db,
    import: DatabaseImport,
    key: DatabaseKey,
    sealer: Arc<dyn Sealer>,
}

/// Reads keys and opens files, so it must not run where tasks do.
fn open(before: &Before, clock: Clock) -> Result<Opened, StartFailure> {
    let world = &before.world;
    let path = database_path(&world.user_data, world.is_development);

    // First of all: until this holds, the other app may be writing to any of it.
    if let Some(shared) = &world.shared_mailbox {
        shared.open().map_err(|error| {
            tracing::warn!(
                cause = std::error::Error::source(&error),
                "the shared mailbox stays closed"
            );
            StartFailure::new(error.to_string())
        })?;
        before.app_settings.reload();
    }

    let sealer = world
        .vault
        .unlock(&path)
        .map_err(|error| StartFailure::new(error.to_string()))?;
    let import = DatabaseImport::new(
        DatabaseImportOptions {
            database: path.clone(),
            is_development: world.is_development,
            is_demo: world.demo_accounts.is_some(),
        },
        Arc::clone(&sealer),
        Arc::clone(&before.shell),
        Arc::clone(&before.events),
    );
    let activation = import
        .activate_waiting()
        .map_err(|error| StartFailure::new(error.to_string()))?;

    // Whether or not the database then opens: the import was the reason for this restart, and it
    // did not happen.
    if let Some((message, detail)) = activation.notice() {
        before.shell.show_startup_notice(message, detail);
    }

    let key =
        database_key(&*sealer, &path).map_err(|error| StartFailure::new(error.to_string()))?;
    let options = DbOptions {
        clock,
        ..DbOptions::new(path)
    };

    Ok(Opened {
        db: Db::open(options, key.clone())?,
        import,
        key,
        sealer,
    })
}

impl Running {
    pub async fn start(before: &Arc<Before>) -> Result<Self, StartFailure> {
        let clock = system_clock();
        let Opened {
            db,
            import,
            key,
            sealer,
        } = {
            let (before, clock) = (Arc::clone(before), Arc::clone(&clock));
            tokio::task::spawn_blocking(move || open(&before, clock))
                .await
                .map_err(|_| StartFailure::new(fallback::START_APP))??
        };
        let world = &before.world;
        let Before { events, shell, .. } = &**before;

        let sign_ins = Arc::new(AccountSignIns::new(
            db.clone(),
            Arc::clone(&sealer),
            world.microsoft.clone().map(|client_id| {
                MicrosoftOauth::new(client_id, world.https.clone(), Arc::clone(&clock))
            }),
            Arc::clone(&clock),
        ));
        let for_servers: Arc<dyn SignIns> = Arc::new(StoredSignIns(Arc::clone(&sign_ins)));
        let account_settings =
            Arc::new(AccountSettingsService::new(db.clone(), Arc::clone(events)));
        let categorization = Arc::new(Categorization {
            settings: Arc::clone(&account_settings),
            ai: OnceLock::new(),
        });
        let brands: Arc<dyn SenderBrands> = Arc::new(Brands::new(
            db.clone(),
            Arc::clone(&world.brands),
            Arc::clone(&clock),
        ));
        let engine = Engine::new(EngineOptions {
            brands: Arc::clone(&brands),
            categorizer: Arc::clone(&categorization) as _,
            clock: Arc::clone(&clock),
            connector: Arc::clone(&world.imap),
            db: db.clone(),
            events: Arc::clone(events),
            inline_image_retention: {
                let settings = Arc::clone(&before.app_settings);
                Arc::new(move || settings.current().inline_image_retention)
            },
            notifier: Arc::new(before.notifications.clone()),
            shell: Arc::clone(shell),
            sign_ins: Arc::clone(&for_servers),
        });
        let ai = Arc::new(AiService::new(
            AiOptions {
                app_version: world.app_version.clone(),
                is_development: world.is_development,
                environment: ToolEnvironment::of_this_process(),
            },
            Arc::new(MailForAi {
                db: db.clone(),
                engine: engine.clone(),
                settings: Arc::clone(&account_settings),
            }) as Arc<dyn AiHost>,
        ));
        // Set once, here, so it cannot be set already.
        let _ = categorization.ai.set(Arc::downgrade(&ai));

        let outgoing = Arc::new(OutgoingAttachments::default());
        let drafts = Arc::new(Drafts::new(
            db.clone(),
            Arc::clone(&outgoing),
            Arc::new(OwnedAttachments::new(&world.user_data)),
            Arc::clone(&before.windows) as _,
            Arc::clone(events),
        ));
        let scheduled = Arc::new(ScheduledMail::new(Arc::clone(&drafts), Arc::clone(&clock)));
        let sender = MailSender::new(
            engine.clone(),
            db.clone(),
            Arc::clone(&world.smtp),
            for_servers,
        );
        let templates = Arc::new(TemplateService::new(db.clone(), Arc::clone(events)));
        let writing_styles = Arc::new(WritingStyleService::new(db.clone(), Arc::clone(events)));
        let accounts = Arc::new(Accounts::new(AccountsParts {
            db: db.clone(),
            events: Arc::clone(events),
            owners: Arc::new(Owners {
                ai: Arc::clone(&ai),
                drafts: Arc::clone(&drafts),
                engine: engine.clone(),
                notifications: before.notifications.clone(),
                scheduled: Arc::clone(&scheduled),
                suspended: Arc::default(),
            }),
            settings: Arc::clone(&account_settings),
            sign_ins,
            templates: Arc::clone(&templates),
            writing_styles: Arc::clone(&writing_styles),
        }));
        let setups = AccountSetups::new(AccountSetupsParts {
            accounts: Arc::clone(&accounts),
            imap: Arc::clone(&world.imap),
            is_demo: world.demo_accounts.is_some(),
            runtime: Handle::current(),
            shell: Arc::clone(shell),
            smtp: Arc::clone(&world.smtp_sign_in),
        });

        let running = Self {
            account_settings,
            accounts,
            ai,
            attachments: Attachments::new(engine.clone(), db.clone(), Arc::clone(shell), clock),
            db: db.clone(),
            drafts,
            import,
            key,
            outgoing,
            scheduled,
            setups,
            templates,
            writing_styles,
            background: Mutex::default(),
            stop: CancellationToken::new(),
            engine: engine.clone(),
        };

        running.prepare(world, &*sealer).await;
        before
            .notifications
            .attach(NotificationsMail { brands, db, engine });
        running.begin(sender, before);

        Ok(running)
    }

    /// Before anything reads or sends mail. None of it keeps the app from opening.
    async fn prepare(&self, world: &World, sealer: &dyn Sealer) {
        // In this order: a file a waiting message needs is copied before strays are deleted.
        let files = match self.drafts.copy_scheduled_files().await {
            Ok(()) => self.drafts.delete_orphaned_files().await,
            failed => failed,
        };
        log_failure("draft files were not tidied up", files);
        self.engine.refresh_unread_badge().await;

        for DemoAccount {
            account,
            display_name,
        } in world.demo_accounts.iter().flatten()
        {
            let added = add_sample_account(
                &self.db,
                sealer,
                account.clone(),
                display_name,
                placeholder_password(),
            )
            .await;

            if added.is_err() {
                tracing::warn!("a demo account was not connected");
            }
        }
    }

    fn begin(&self, sender: MailSender, before: &Before) {
        let engine = self.engine.clone();
        let starting = tokio::spawn(async move { engine.start().await });

        let (scheduled, notifications) =
            (Arc::clone(&self.scheduled), before.notifications.clone());
        let is_online = Arc::clone(&before.world.is_online);
        let stop = self.stop.clone();
        let sending = tokio::spawn(async move {
            let delivery = ScheduledSender::new(sender, move || is_online());
            scheduled.run(&delivery, &notifications, &stop).await;
        });

        let (engine, stop) = (self.engine.clone(), self.stop.clone());
        let warming = tokio::spawn(async move {
            tokio::select! {
                () = stop.cancelled() => {}
                () = sleep(WARM_AFTER) => engine.warm_correspondents().await,
            }
        });

        self.background
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend([starting, sending, warming]);
    }

    /// Takes everything down so that nothing is lost or sent twice. A step that takes too long is
    /// left behind: what it had not finished, the next start finishes.
    ///
    /// `kept` ends once what the user wrote or decided last is stored.
    pub async fn stop(&self, kept: impl Future<Output = ()>) {
        let storing = async {
            let stored = timeout(
                STORING,
                join3(
                    kept,
                    self.scheduled.sends_stored(),
                    self.engine.changes_saved(),
                ),
            )
            .await;

            if stored.is_err() {
                tracing::error!("quitting did not wait for what the user did last to be stored");
            }
        };
        let last_changes = async {
            self.engine.changes_saved().await;
            let _ = timeout(LAST_CHANGES, self.engine.finish_changes()).await;
        };
        join(
            storing,
            within(
                "sending the last of it, and the last changes",
                join4(
                    self.ai.stop(),
                    self.import.stop(),
                    self.scheduled.finish_sends(),
                    last_changes,
                ),
            ),
        )
        .await;

        self.stop.cancel();
        let background = std::mem::take(
            &mut *self
                .background
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
        within("mail on its way", futures::future::join_all(background)).await;
        within("syncing", self.engine.stop()).await;

        if let Some(closed) = within("closing the database", self.db.close()).await {
            log_failure("the database did not close", closed);
        }
    }
}

async fn within<T>(step: &'static str, work: impl Future<Output = T>) -> Option<T> {
    let done = timeout(STEP, work).await.ok();

    if done.is_none() {
        tracing::warn!(step, "quitting did not wait for a step to end");
    }

    done
}

fn log_failure(what: &'static str, result: Result<(), StoreError>) {
    if let Err(error) = result {
        tracing::warn!(%error, "{what}");
    }
}

/// The database of versions before the mail engine. Only whether it exists is ever checked.
pub fn legacy_database(user_data: &Path, is_development: bool) -> PathBuf {
    user_data.join("database").join(if is_development {
        "app.dev.sqlite"
    } else {
        "app.sqlite"
    })
}
