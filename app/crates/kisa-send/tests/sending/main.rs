//! Sending through the real engine and store, to the demo's mail servers.

mod servers;

/// The engine's own test harness.
#[allow(dead_code, reason = "each crate's tests use a part of it")]
#[path = "../../../kisa-engine/tests/engine/support/mod.rs"]
mod support;

use std::sync::{Arc, Mutex};

use kisa_contracts::{AccountId, HtmlAndText};
use kisa_demo::server::{Command, FOLDER_SERVER_CAPABILITIES, Folder, ServerKind, ServerOptions};
use kisa_demo::{MemoryServer, placeholder_password};
use kisa_engine::EngineError;
use kisa_engine::ports::SignIns;
use kisa_mail::session::ImapAuth;
use kisa_mail::smtp::HandOverPermit;
use kisa_mail::store::{DialectKind, MailAccount};
use kisa_mail::{Fut, MailError};
use kisa_send::mail_send::{MailSender, NewMail, OutgoingMail, Recipients};

use support::World;

/// Access tokens numbered as they are asked for.
#[derive(Default)]
struct Tokens {
    given: Mutex<u32>,
    refused: Mutex<u32>,
}

impl SignIns for Tokens {
    fn resolve<'a>(&'a self, account: &'a MailAccount) -> Fut<'a, Result<ImapAuth, MailError>> {
        *self.given.lock().expect("no panic") += 1;

        Box::pin(async move {
            Ok(ImapAuth::OAuth {
                user: account.username.clone(),
                access_token: placeholder_password(),
                expires_at: i64::MAX,
            })
        })
    }

    fn refused<'a>(&'a self, _: &'a AccountId, _: &'a ImapAuth) -> Fut<'a, ()> {
        *self.refused.lock().expect("no panic") += 1;

        Box::pin(async {})
    }
}

struct Mailroom {
    sender: MailSender,
    tokens: Arc<Tokens>,
    world: World,
}

impl Mailroom {
    fn new(world: World) -> Self {
        let tokens = Arc::new(Tokens::default());
        let sender = MailSender::new(
            world.engine.clone(),
            world.db.clone(),
            Arc::new(world.servers.clone()),
            Arc::clone(&tokens) as Arc<dyn SignIns>,
        );
        Self {
            sender,
            tokens,
            world,
        }
    }

    /// The account's mail is cached, and its server records from here on.
    async fn open(server: (MemoryServer, DialectKind)) -> Self {
        let room = Self::new(World::synced([server]).await);
        room.server().record_commands();

        room
    }

    async fn send(&self, mail: OutgoingMail) -> Result<Vec<String>, EngineError> {
        send(&self.sender, mail).await
    }

    fn server(&self) -> &MemoryServer {
        self.world.server(&me())
    }

    /// The messages handed to the server, each with everyone it goes to.
    fn sent(&self) -> Vec<(Vec<String>, String)> {
        self.server()
            .commands()
            .into_iter()
            .filter_map(|command| match command {
                Command::Send { envelope, message } => Some((envelope.to, text(&message))),
                _ => None,
            })
            .collect()
    }

    /// The copies Kisa added itself, each with its mailbox.
    fn appended(&self) -> Vec<(String, String)> {
        self.server()
            .commands()
            .into_iter()
            .filter_map(|command| match command {
                Command::Append { path, message, .. } => Some((path, text(&message))),
                _ => None,
            })
            .collect()
    }

    fn cached_copies(&self, path: &str) -> usize {
        self.world
            .column::<String>("SELECT mailbox_path FROM mail_message_locations")
            .into_iter()
            .filter(|cached| cached == path)
            .count()
    }
}

async fn send(sender: &MailSender, mail: OutgoingMail) -> Result<Vec<String>, EngineError> {
    let written = sender.write(mail).await?;

    sender.hand_over(written, permit()).await
}

fn permit() -> HandOverPermit {
    Arc::new(|| Box::pin(async { true }))
}

fn text(message: &[u8]) -> String {
    String::from_utf8(message.to_vec()).expect("Kisa writes ASCII")
}

fn me() -> AccountId {
    support::account("me@example.com")
}

fn body() -> HtmlAndText {
    HtmlAndText {
        html: "<p>Hi</p>".to_owned(),
        text: "Hi".to_owned(),
    }
}

fn new_mail() -> NewMail {
    NewMail {
        account_id: me(),
        attachments: Vec::new(),
        body: body(),
        message_id: None,
        recipients: Recipients::parse(
            &["Friend <friend@example.com>".to_owned()],
            &[],
            &["hidden@example.com".to_owned()],
        )
        .expect("they are addresses"),
        subject: "Plans".to_owned(),
    }
}

/// An account whose server files what it sends, a moment later.
async fn open_outlook() -> Mailroom {
    let server = MemoryServer::new(ServerOptions {
        account_id: me(),
        capabilities: FOLDER_SERVER_CAPABILITIES,
        files_sent_mail: true,
        folders: &[
            Folder::named("INBOX"),
            Folder::special("Sent Items", "\\Sent"),
        ],
        kind: ServerKind::Folders,
    });
    let world = World::new([(server, DialectKind::Generic)]);
    world.execute("UPDATE mail_accounts SET provider = 'outlook'");
    world.engine.start().await;
    world.catch_up().await;
    let room = Mailroom::new(world);
    room.server().record_commands();

    room
}
