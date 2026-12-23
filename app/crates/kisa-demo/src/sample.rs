//! The accounts and mail demo mode shows, from `data/sample-mail.json`.

use jiff::Timestamp;
use kisa_contracts::{
    AccountId, AccountProvider, DisplayName, EpochMs, MailServer, ServerSecurity,
};
use kisa_mail::store::{DialectKind, MailAccount};
use secrecy::SecretString;
use serde::Deserialize;

use crate::server::{
    Delivery, FOLDER_SERVER_CAPABILITIES, Folder, GMAIL_SERVER_CAPABILITIES, MemoryServer,
    MemoryServers, Message, ServerKind, ServerOptions,
};

const SAMPLE_MAIL: &str = include_str!("../data/sample-mail.json");

const MINUTE: EpochMs = 60_000;

/// One launch's sample accounts, with their mail on servers in memory.
#[derive(Clone)]
pub struct Demo {
    /// In the order the sidebar lists them.
    pub accounts: Vec<DemoAccount>,
    /// The IMAP and SMTP ports the engine is given.
    pub servers: MemoryServers,
}

/// What the account's row in the database is written from, with [`placeholder_password`] as its
/// sign-in. The engine then reads its mail as it reads any account's and builds the cache itself.
#[derive(Clone, Debug)]
pub struct DemoAccount {
    pub account: MailAccount,
    pub display_name: DisplayName,
}

/// Not a secret: a demo account signs in to nothing. It is sealed like any app password so that
/// the engine reads the account's sign-in the usual way. The Outlook account has one too, where a
/// real one keeps a Microsoft refresh token: renewing a token would ask Microsoft's servers.
pub fn placeholder_password() -> SecretString {
    SecretString::from("demo")
}

impl Demo {
    /// Every message is dated back from `now`, so the list always reads as today's.
    pub fn start(now: EpochMs) -> Self {
        let sample: Vec<SampleAccount> = serde_json::from_str(SAMPLE_MAIL)
            .expect("the export script writes the sample mail as it is read here");

        Self {
            servers: MemoryServers::new(sample.iter().map(|account| account.server(now))),
            accounts: sample
                .into_iter()
                .map(SampleAccount::into_account)
                .collect(),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SampleAccount {
    account_id: AccountId,
    dialect: String,
    display_name: String,
    email: String,
    files_sent_mail: bool,
    folders: Vec<SampleFolder>,
    host: String,
    /// Oldest first, so that UIDs rise with time as they do on a server.
    messages: Vec<SampleMessage>,
    provider: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SampleFolder {
    path: String,
    #[serde(default = "selectable")]
    selectable: bool,
    special_use: Option<String>,
}

const fn selectable() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SampleMessage {
    /// Where it is kept: every folder it is in, or the one mailbox Gmail holds it in.
    filings: Vec<SampleFiling>,
    flags: Vec<String>,
    gmail_thread_id: Option<String>,
    /// The whole message, with `{date}` for the value of its `Date` header.
    message: String,
    minutes_ago: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SampleFiling {
    #[serde(default)]
    gmail_labels: Vec<String>,
    path: String,
}

impl SampleAccount {
    fn dialect(&self) -> DialectKind {
        DialectKind::parse(&self.dialect).expect("the sample names a dialect")
    }

    fn server(&self, now: EpochMs) -> MemoryServer {
        let (kind, capabilities) = match self.dialect() {
            DialectKind::Generic => (ServerKind::Folders, FOLDER_SERVER_CAPABILITIES),
            DialectKind::Gmail => (ServerKind::Gmail, GMAIL_SERVER_CAPABILITIES),
        };
        let folders: Vec<Folder<'_>> = self
            .folders
            .iter()
            .map(|folder| Folder {
                path: &folder.path,
                selectable: folder.selectable,
                special_use: folder.special_use.as_deref(),
            })
            .collect();
        let server = MemoryServer::new(ServerOptions {
            account_id: self.account_id.clone(),
            capabilities,
            files_sent_mail: self.files_sent_mail,
            folders: &folders,
            kind,
        });

        for sample in &self.messages {
            let sent_at = now - sample.minutes_ago * MINUTE;
            let raw = sample.message.replacen("{date}", &header_date(sent_at), 1);
            let message = Message::parse(raw.as_bytes());

            for filing in &sample.filings {
                server.deliver(
                    &filing.path,
                    message.clone(),
                    Delivery {
                        flags: sample.flags.clone(),
                        gmail_labels: filing.gmail_labels.clone(),
                        gmail_message_id: None,
                        gmail_thread_id: sample.gmail_thread_id.clone(),
                        internal_date: sent_at,
                    },
                );
            }
        }

        server
    }

    fn into_account(self) -> DemoAccount {
        let server = |port, security| MailServer {
            host: self.host.clone(),
            port,
            security,
        };

        DemoAccount {
            account: MailAccount {
                dialect: self.dialect(),
                imap: server(993, ServerSecurity::Tls),
                provider: AccountProvider::parse(&self.provider)
                    .expect("the sample names a provider"),
                smtp: server(587, ServerSecurity::StartTls),
                username: self.email.clone(),
                email: self.email,
                account_id: self.account_id,
            },
            display_name: DisplayName::new(self.display_name).expect("the sample names a person"),
        }
    }
}

/// An RFC 5322 date in UTC, as Kisa's own messages carry it.
fn header_date(at: EpochMs) -> String {
    Timestamp::from_millisecond(at)
        .expect("the demo runs in a year a date can have")
        .strftime("%a, %d %b %Y %H:%M:%S +0000")
        .to_string()
}
