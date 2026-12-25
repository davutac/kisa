use std::path::Path;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use kisa_contracts::{
    Account, AccountId, AccountProvider, AppPassword, EventSink, KisaEvent, MailServer,
    MailServers, MicrosoftAccountSetup, PasswordAccountSetup, Reply, Sealer, ServerSecurity,
    Zeroizing,
};
use kisa_db::{Clock, DatabaseKey, Db, DbOptions, Lane};
use kisa_demo::server::{
    Folder, GMAIL_SERVER_CAPABILITIES, MemoryServer, MemoryServers, ServerKind, ServerOptions,
};
use kisa_mail::session::{ImapAuth, ImapConnectRequest, ImapConnector, ImapSession};
use kisa_mail::smtp::{SmtpSignIn, SmtpSignInRequest};
use kisa_mail::store::{DialectKind, MailAccount};
use kisa_mail::{Fut, MailError};
use kisa_secrets::{MemoryKeyStore, SecretSealer, SignIn};
use kisa_settings::{AccountSettingsService, TemplateService, WritingStyleService};
use secrecy::{ExposeSecret, SecretString};
use tempfile::TempDir;

use super::shell::FakeShell;
use super::token_endpoint::FakeEndpoint;
use crate::microsoft::{MicrosoftClientId, MicrosoftOauth};
use crate::rows;
use crate::{
    AccountOwners, AccountSetups, AccountSetupsParts, AccountSignIns, Accounts, AccountsParts,
    WorkSuspension,
};

pub const CLIENT_ID: &str = "11111111-2222-3333-4444-555555555555";
pub const PASSWORD: &str = "abcd efgh ijkl mnop";
pub const GMAIL: &str = "person@gmail.com";
pub const ICLOUD: &str = "name@icloud.com";
pub const OUTLOOK: &str = "person@outlook.com";
pub const OTHER: &str = "me@example.org";
pub const NOW: i64 = 1_800_000_000_000;

const PLAIN: &[&str] = &["IMAP4REV1"];

pub fn id(address: &str) -> AccountId {
    AccountId::new(address).unwrap()
}

pub fn client_id() -> MicrosoftClientId {
    MicrosoftClientId::parse(Some(CLIENT_ID)).unwrap()
}

/// What an account signs in with, as one line. Only made-up secrets reach it.
pub fn shown(auth: &ImapAuth) -> String {
    match auth {
        ImapAuth::Password { user, password } => {
            format!("{user} password {}", password.expose_secret())
        }
        ImapAuth::OAuth {
            user, access_token, ..
        } => format!("{user} token {}", access_token.expose_secret()),
    }
}

/// A sign-in the mail servers were offered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attempt {
    pub server: MailServer,
    pub auth: String,
}

/// Mail servers for every address the tests use, which record what they are offered.
#[derive(Clone)]
pub struct Servers {
    pub memory: MemoryServers,
    pub attempts: Arc<Mutex<Vec<Attempt>>>,
}

impl Servers {
    fn new() -> Self {
        Self {
            memory: MemoryServers::new([
                gmail_server(GMAIL, true),
                gmail_server("person@workspace.example", true),
                gmail_server("hidden@gmail.com", false),
                plain_server(ICLOUD),
                plain_server(OUTLOOK),
                plain_server("person@contoso.example"),
                plain_server(OTHER),
                plain_server("name@me.com"),
            ]),
            attempts: Arc::default(),
        }
    }

    pub fn of(&self, address: &str) -> &MemoryServer {
        self.memory.of(&id(address)).unwrap()
    }

    pub fn attempts(&self) -> Vec<Attempt> {
        self.attempts.lock().unwrap().clone()
    }

    fn record(&self, server: &MailServer, auth: &ImapAuth) {
        self.attempts.lock().unwrap().push(Attempt {
            server: server.clone(),
            auth: shown(auth),
        });
    }
}

fn plain_server(address: &str) -> MemoryServer {
    MemoryServer::new(ServerOptions {
        account_id: id(address),
        capabilities: PLAIN,
        files_sent_mail: false,
        folders: &[Folder::named("INBOX")],
        kind: ServerKind::Folders,
    })
}

fn gmail_server(address: &str, shows_all_mail: bool) -> MemoryServer {
    let folders = [
        Folder::named("INBOX"),
        Folder::special("[Gmail]/Trash", "\\Trash"),
        Folder::special("[Gmail]/All Mail", "\\All"),
    ];

    MemoryServer::new(ServerOptions {
        account_id: id(address),
        capabilities: GMAIL_SERVER_CAPABILITIES,
        files_sent_mail: true,
        folders: if shows_all_mail {
            &folders
        } else {
            &folders[..2]
        },
        kind: ServerKind::Gmail,
    })
}

impl ImapConnector for Servers {
    fn connect(
        &self,
        request: ImapConnectRequest,
    ) -> Fut<'_, Result<Box<dyn ImapSession>, MailError>> {
        self.record(&request.server, &request.auth);
        self.memory.connect(request)
    }
}

impl SmtpSignIn for Servers {
    fn verify(&self, request: SmtpSignInRequest) -> Fut<'_, Result<(), MailError>> {
        self.record(&request.server, &request.auth);
        self.memory.verify(request)
    }
}

/// The parts of the app that keep mail, as one list of what they were asked, in order.
#[derive(Default)]
pub struct FakeOwners {
    pub calls: Arc<Mutex<Vec<String>>>,
    /// The step that fails, by its name in `calls`.
    pub fails: Mutex<Option<&'static str>>,
    /// Work that is still running: a suspension waits for it.
    pub busy: tokio::sync::Mutex<()>,
}

impl FakeOwners {
    pub fn take_calls(&self) -> Vec<String> {
        std::mem::take(&mut self.calls.lock().unwrap())
    }

    fn step<'a>(&'a self, name: &'static str, account_id: &'a AccountId) -> Fut<'a, Reply<()>> {
        Box::pin(async move {
            self.calls
                .lock()
                .unwrap()
                .push(format!("{name} {account_id}"));

            if *self.fails.lock().unwrap() == Some(name) {
                Err("Could not delete it".into())
            } else {
                Ok(())
            }
        })
    }
}

struct Resume(Arc<Mutex<Vec<String>>>, AccountId);

impl Drop for Resume {
    fn drop(&mut self) {
        self.0.lock().unwrap().push(format!("resume {}", self.1));
    }
}

impl AccountOwners for FakeOwners {
    fn connected(&self, account_id: &AccountId) {
        self.calls
            .lock()
            .unwrap()
            .push(format!("connected {account_id}"));
    }

    fn suspend<'a>(&'a self, account_id: &'a AccountId) -> Fut<'a, WorkSuspension> {
        Box::pin(async move {
            drop(self.busy.lock().await);
            self.calls
                .lock()
                .unwrap()
                .push(format!("suspend {account_id}"));

            Box::new(Resume(Arc::clone(&self.calls), account_id.clone())) as WorkSuspension
        })
    }

    fn forget_mail<'a>(&'a self, account_id: &'a AccountId) -> Fut<'a, Reply<()>> {
        self.step("mail", account_id)
    }

    fn forget_scheduled_mail<'a>(&'a self, account_id: &'a AccountId) -> Fut<'a, Reply<()>> {
        self.step("scheduled", account_id)
    }

    fn forget_drafts<'a>(&'a self, account_id: &'a AccountId) -> Fut<'a, Reply<()>> {
        self.step("drafts", account_id)
    }
}

/// A row as it is stored, with its sign-in opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stored {
    pub account: MailAccount,
    pub sign_in: String,
}

pub struct World {
    pub db: Db,
    pub sealer: Arc<dyn Sealer>,
    pub now: Arc<AtomicI64>,
    pub events: Arc<Mutex<Vec<KisaEvent>>>,
    pub shell: Arc<FakeShell>,
    pub endpoint: Arc<FakeEndpoint>,
    pub servers: Servers,
    pub owners: Arc<FakeOwners>,
    pub sign_ins: Arc<AccountSignIns>,
    pub accounts: Arc<Accounts>,
    pub setups: AccountSetups,
    _directory: TempDir,
}

#[derive(Clone, Copy, Default)]
pub struct Build {
    pub without_microsoft: bool,
    pub is_demo: bool,
}

impl World {
    pub fn new() -> Self {
        Self::built(Build::default())
    }

    pub fn built(build: Build) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("mail.sqlite");
        let now = Arc::new(AtomicI64::new(NOW));
        let clock: Clock = {
            let now = Arc::clone(&now);
            Arc::new(move || now.load(Ordering::SeqCst))
        };
        let sealer = sealer(&path);
        let key = DatabaseKey::from_bytes(&[7; 32]).unwrap();
        let db = Db::open(
            DbOptions {
                clock: Arc::clone(&clock),
                ..DbOptions::new(&path)
            },
            key,
        )
        .unwrap();

        let events: Arc<Mutex<Vec<KisaEvent>>> = Arc::default();
        let sink: Arc<dyn EventSink> = {
            let events = Arc::clone(&events);
            Arc::new(move |event: KisaEvent| events.lock().unwrap().push(event))
        };
        let shell = Arc::new(FakeShell::new());
        let endpoint = Arc::new(FakeEndpoint::default());
        let servers = Servers::new();
        let owners = Arc::new(FakeOwners::default());
        let microsoft = (!build.without_microsoft).then(|| {
            MicrosoftOauth::with_endpoint(client_id(), endpoint.clone(), Arc::clone(&clock))
        });
        let sign_ins = Arc::new(AccountSignIns::new(
            db.clone(),
            Arc::clone(&sealer),
            microsoft,
            clock,
        ));
        let accounts = Arc::new(Accounts::new(AccountsParts {
            db: db.clone(),
            events: Arc::clone(&sink),
            owners: owners.clone(),
            settings: Arc::new(AccountSettingsService::new(db.clone(), Arc::clone(&sink))),
            sign_ins: Arc::clone(&sign_ins),
            templates: Arc::new(TemplateService::new(db.clone(), Arc::clone(&sink))),
            writing_styles: Arc::new(WritingStyleService::new(db.clone(), sink)),
        }));
        let setups = AccountSetups::new(AccountSetupsParts {
            accounts: Arc::clone(&accounts),
            imap: Arc::new(servers.clone()),
            is_demo: build.is_demo,
            runtime: tokio::runtime::Handle::current(),
            shell: shell.clone(),
            smtp: Arc::new(servers.clone()),
        });

        Self {
            db,
            sealer,
            now,
            events,
            shell,
            endpoint,
            servers,
            owners,
            sign_ins,
            accounts,
            setups,
            _directory: directory,
        }
    }

    /// Connects an account behind Kisa's back.
    pub async fn connect(&self, address: &str, sign_in: SignIn) {
        let provider = match address {
            GMAIL | "hidden@gmail.com" => AccountProvider::Gmail,
            ICLOUD => AccountProvider::Icloud,
            _ if matches!(sign_in, SignIn::MicrosoftOauth { .. }) => AccountProvider::Outlook,
            _ => AccountProvider::Imap,
        };
        let account = MailAccount {
            account_id: id(address),
            dialect: if provider == AccountProvider::Gmail {
                DialectKind::Gmail
            } else {
                DialectKind::Generic
            },
            email: address.to_owned(),
            imap: server("imap.stored.example", 993),
            provider,
            smtp: server("smtp.stored.example", 465),
            username: format!("login-{address}"),
        };
        let credentials = sign_in.seal(&*self.sealer, &account.account_id).unwrap();

        self.write(move |transaction, now| {
            rows::insert(
                transaction,
                &account,
                Some("Stored Name"),
                &credentials,
                now,
            )
        })
        .await;
    }

    pub async fn connect_password(&self, address: &str) {
        self.connect(
            address,
            SignIn::Password(SecretString::from("old-password")),
        )
        .await;
    }

    pub async fn connect_microsoft(&self, address: &str) {
        self.connect(address, microsoft_sign_in("refresh-old"))
            .await;
    }

    pub async fn write(
        &self,
        job: impl FnOnce(&kisa_db::rusqlite::Transaction<'_>, i64) -> kisa_db::rusqlite::Result<()>
        + Send
        + 'static,
    ) {
        self.db
            .write(Lane::Foreground, "Could not prepare", job)
            .await
            .unwrap();
    }

    pub async fn execute(&self, sql: &'static str) {
        self.write(move |transaction, _| transaction.execute_batch(sql))
            .await;
    }

    pub async fn count(&self, sql: &'static str) -> i64 {
        self.db
            .read("Could not count", move |connection| {
                connection.query_row(sql, [], |row| row.get(0))
            })
            .await
            .unwrap()
    }

    pub async fn stored(&self, address: &str) -> Option<Stored> {
        let account_id = id(address);
        let wanted = account_id.clone();
        let (account, credentials) = self
            .db
            .read("Could not read back", move |connection| {
                let account = rows::find(connection, &wanted)?;
                Ok(account.zip(rows::sign_in(connection, &wanted)?))
            })
            .await
            .unwrap()
            .map(|(account, (_, credentials))| (account, credentials))?;
        let sign_in = match SignIn::open(&*self.sealer, &account_id, &credentials).unwrap() {
            SignIn::Password(password) => format!("password {}", password.expose_secret()),
            SignIn::MicrosoftOauth { refresh_token } => {
                format!("microsoft {}", refresh_token.expose_secret())
            }
        };

        Some(Stored { account, sign_in })
    }

    pub async fn addresses(&self) -> Vec<String> {
        addresses(&self.accounts.list().await.unwrap())
    }

    /// The account lists announced since last asked.
    pub fn take_announced(&self) -> Vec<Vec<String>> {
        std::mem::take(&mut *self.events.lock().unwrap())
            .into_iter()
            .filter_map(|event| match event {
                KisaEvent::AccountsChanged(accounts) => Some(addresses(&accounts.unwrap())),
                _ => None,
            })
            .collect()
    }
}

pub fn addresses(accounts: &[Account]) -> Vec<String> {
    accounts
        .iter()
        .map(|account| account.account_id.to_string())
        .collect()
}

pub fn microsoft_sign_in(refresh_token: &str) -> SignIn {
    SignIn::MicrosoftOauth {
        refresh_token: SecretString::from(refresh_token),
    }
}

fn sealer(database: &Path) -> Arc<dyn Sealer> {
    Arc::new(SecretSealer::unlock(&MemoryKeyStore::default(), database).unwrap())
}

pub fn server(host: &str, port: u16) -> MailServer {
    MailServer {
        host: host.to_owned(),
        port,
        security: ServerSecurity::Tls,
    }
}

/// Servers typed by hand.
pub fn typed_servers() -> MailServers {
    MailServers {
        imap: server("imap.example.org", 993),
        smtp: server("smtp.example.org", 465),
    }
}

pub fn password_setup(email: &str, password: &str) -> PasswordAccountSetup {
    PasswordAccountSetup {
        email: email.to_owned(),
        name: None,
        password: AppPassword::new(Zeroizing::new(password.to_owned())).unwrap(),
        servers: None,
    }
}

pub fn microsoft_setup(email: &str) -> MicrosoftAccountSetup {
    MicrosoftAccountSetup {
        email: email.to_owned(),
        name: None,
    }
}
