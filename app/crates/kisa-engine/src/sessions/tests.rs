//! Opening, keeping and closing connections. The connector and the sign-ins are stand-ins.

use std::collections::VecDeque;
use std::sync::atomic::AtomicUsize;

use futures::FutureExt;
use kisa_contracts::{AccountProvider, MailServer, ServerSecurity};
use kisa_demo::server::{Command, Folder, MemoryServer, ServerKind, ServerOptions};
use kisa_mail::Fut;
use kisa_mail::store::DialectKind;
use secrecy::{ExposeSecret, SecretString};

use super::*;

fn account(id: &str) -> MailAccount {
    MailAccount {
        account_id: AccountId::new(id).expect("a valid id"),
        dialect: DialectKind::Generic,
        email: id.to_owned(),
        imap: MailServer {
            host: "imap.example.com".to_owned(),
            port: 993,
            security: ServerSecurity::Tls,
        },
        provider: AccountProvider::Outlook,
        smtp: MailServer {
            host: "smtp.example.com".to_owned(),
            port: 465,
            security: ServerSecurity::Tls,
        },
        username: id.to_owned(),
    }
}

fn token(value: &str) -> ImapAuth {
    ImapAuth::OAuth {
        access_token: SecretString::from(value),
        expires_at: 0,
        user: "me".to_owned(),
    }
}

fn password() -> ImapAuth {
    ImapAuth::Password {
        password: SecretString::from("app-password"),
        user: "me".to_owned(),
    }
}

/// Hands out these sign-ins, then the last one again and again.
struct Handout {
    next: Mutex<VecDeque<ImapAuth>>,
    refused: AtomicUsize,
}

impl Handout {
    fn new(sign_ins: impl IntoIterator<Item = ImapAuth>) -> Arc<Self> {
        Arc::new(Self {
            next: Mutex::new(sign_ins.into_iter().collect()),
            refused: AtomicUsize::new(0),
        })
    }
}

impl SignIns for Handout {
    fn resolve<'a>(&'a self, _: &'a MailAccount) -> Fut<'a, Result<ImapAuth, MailError>> {
        let mut next = self.next.lock().expect("no panic");
        let auth = if next.len() > 1 {
            next.pop_front()
        } else {
            next.front().cloned()
        };

        Box::pin(async move { Ok(auth.expect("a sign-in to hand out")) })
    }

    fn refused<'a>(&'a self, _: &'a AccountId, _: &'a ImapAuth) -> Fut<'a, ()> {
        self.refused.fetch_add(1, Ordering::SeqCst);

        Box::pin(async {})
    }
}

#[derive(Clone, Copy)]
enum Refusal {
    Auth,
    Network,
}

type Rule = Box<dyn Fn(&str) -> Option<Refusal> + Send + Sync>;

struct Connector {
    /// What was offered to the server: an access token, or the word "password".
    offered: Mutex<Vec<String>>,
    refuses: Rule,
    server: MemoryServer,
}

impl Connector {
    fn new(refuses: impl Fn(&str) -> Option<Refusal> + Send + Sync + 'static) -> Arc<Self> {
        let account_id = AccountId::new("me@example.com").expect("a valid id");

        Arc::new(Self {
            offered: Mutex::default(),
            refuses: Box::new(refuses),
            server: MemoryServer::new(ServerOptions {
                account_id,
                capabilities: &[],
                files_sent_mail: false,
                folders: &[Folder::named("INBOX")],
                kind: ServerKind::Folders,
            }),
        })
    }

    fn offered(&self) -> Vec<String> {
        self.offered.lock().expect("no panic").clone()
    }
}

impl ImapConnector for Connector {
    fn connect(
        &self,
        request: ImapConnectRequest,
    ) -> Fut<'_, Result<Box<dyn ImapSession>, MailError>> {
        let offered = match &request.auth {
            ImapAuth::OAuth { access_token, .. } => access_token.expose_secret().to_owned(),
            ImapAuth::Password { .. } => "password".to_owned(),
        };
        let refusal = (self.refuses)(&offered);
        self.offered.lock().expect("no panic").push(offered);
        let account_id = request.account_id;

        Box::pin(async move {
            match refusal {
                Some(Refusal::Auth) => Err(MailError::Auth {
                    account_id,
                    message: "refused".to_owned(),
                }),
                Some(Refusal::Network) => Err(MailError::Connection {
                    account_id,
                    message: "unreachable".to_owned(),
                }),
                None => Ok(Box::new(self.server.session()) as Box<dyn ImapSession>),
            }
        })
    }
}

fn sessions(connector: &Arc<Connector>, handout: &Arc<Handout>) -> Arc<Sessions> {
    Sessions::new(
        Arc::clone(connector) as Arc<dyn ImapConnector>,
        Arc::clone(handout) as Arc<dyn SignIns>,
        Handle::current(),
    )
}

/// Opens the lane and ends its work this way, as the engine does.
async fn use_lane(
    sessions: &Arc<Sessions>,
    account: &MailAccount,
    lane: SessionLane,
) -> Result<(), MailError> {
    sessions.lease(account, lane).await?.settle(Ok(())).await
}

async fn settle() {
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
}

#[tokio::test]
async fn renews_an_access_token_the_server_refuses_and_signs_in_with_the_new_one() {
    let connector = Connector::new(|offered| (offered == "stale").then_some(Refusal::Auth));
    let handout = Handout::new([token("stale"), token("fresh")]);
    let sessions = sessions(&connector, &handout);

    use_lane(
        &sessions,
        &account("me@example.com"),
        SessionLane::Background,
    )
    .await
    .expect("it opens");

    assert_eq!(connector.offered(), ["stale", "fresh"]);
    // Reporting the refusal is what makes the next token a new one.
    assert_eq!(handout.refused.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn gives_up_once_the_renewed_token_is_refused_too() {
    let connector = Connector::new(|_| Some(Refusal::Auth));
    let handout = Handout::new([token("stale"), token("fresh")]);

    let opened = use_lane(
        &sessions(&connector, &handout),
        &account("me@example.com"),
        SessionLane::Background,
    )
    .await;

    assert!(matches!(opened, Err(MailError::Auth { .. })));
    assert_eq!(connector.offered(), ["stale", "fresh"]);
    assert_eq!(handout.refused.load(Ordering::SeqCst), 2);
}

/// Offering it again would count as another wrong password, and lock some accounts.
#[tokio::test]
async fn offers_a_refused_password_only_once() {
    let connector = Connector::new(|_| Some(Refusal::Auth));
    let handout = Handout::new([password()]);

    let opened = use_lane(
        &sessions(&connector, &handout),
        &account("me@example.com"),
        SessionLane::Background,
    )
    .await;

    assert!(matches!(opened, Err(MailError::Auth { .. })));
    assert_eq!(connector.offered(), ["password"]);
}

#[tokio::test]
async fn does_not_renew_a_token_over_a_server_that_could_not_be_reached() {
    let connector = Connector::new(|_| Some(Refusal::Network));
    let handout = Handout::new([token("good")]);

    let opened = use_lane(
        &sessions(&connector, &handout),
        &account("me@example.com"),
        SessionLane::Background,
    )
    .await;

    assert!(matches!(opened, Err(MailError::Connection { .. })));
    assert_eq!(connector.offered(), ["good"]);
    assert_eq!(handout.refused.load(Ordering::SeqCst), 0);
}

/// Its state is unknown: the next command could read the answer to the one that was dropped.
#[tokio::test(start_paused = true)]
async fn keeps_a_connection_only_after_work_that_ended_well_and_for_two_minutes() {
    let connector = Connector::new(|_| None);
    let sessions = sessions(&connector, &Handout::new([password()]));
    let me = account("me@example.com");
    let lane = SessionLane::Foreground;
    let opened = || connector.offered().len();

    for _ in 0..2 {
        use_lane(&sessions, &me, lane).await.expect("it opens");
    }
    assert_eq!(opened(), 1);

    drop(sessions.lease(&me, lane).await.expect("it is open"));
    use_lane(&sessions, &me, lane).await.expect("it opens");
    assert_eq!(opened(), 2);

    let lease = sessions.lease(&me, lane).await.expect("it is open");
    let failed: Result<(), _> = lease
        .settle(Err(MailError::Throttled {
            account_id: me.account_id.clone(),
            message: "slow down".to_owned(),
            retry_after: None,
        }))
        .await;
    assert!(failed.is_err());
    use_lane(&sessions, &me, lane).await.expect("it opens");
    assert_eq!(opened(), 3);

    // One opened before a sleep is not trusted after it, whether it was in use or not.
    let lease = sessions.lease(&me, lane).await.expect("it is open");
    sessions.computer_slept();
    lease.settle(Ok(())).await.expect("the work ended well");
    use_lane(&sessions, &me, lane).await.expect("it opens");
    sessions.computer_slept();
    use_lane(&sessions, &me, lane).await.expect("it opens");
    assert_eq!(opened(), 5);

    settle().await;
    tokio::time::advance(IDLE_CLOSE).await;
    settle().await;
    use_lane(&sessions, &me, lane).await.expect("it opens");
    assert_eq!(opened(), 6);
}

#[tokio::test]
async fn gives_each_lane_a_connection_and_one_user_at_a_time() {
    let connector = Connector::new(|_| None);
    let sessions = sessions(&connector, &Handout::new([password()]));
    let me = account("me@example.com");
    let background = sessions
        .lease(&me, SessionLane::Background)
        .await
        .expect("it opens");

    // What the user waits for does not queue behind background work.
    use_lane(&sessions, &me, SessionLane::Foreground)
        .await
        .expect("it opens");
    let mut second = Box::pin(sessions.lease(&me, SessionLane::Background));
    assert!((&mut second).now_or_never().is_none());

    background.settle(Ok(())).await.expect("it ended well");
    second.await.expect("it is free");
    assert_eq!(connector.offered().len(), 2);
}

/// One still in use when its account is disconnected must not be left open afterwards.
#[tokio::test]
async fn closing_an_account_keeps_no_connection_that_was_in_use() {
    let connector = Connector::new(|_| None);
    let sessions = sessions(&connector, &Handout::new([password()]));
    let me = account("me@example.com");
    connector.server.record_commands();
    let lease = sessions
        .lease(&me, SessionLane::Foreground)
        .await
        .expect("it opens");

    sessions.close_account(&me.account_id).await;
    lease.settle(Ok(())).await.expect("it ended well");

    let commands = connector.server.commands();
    assert!(matches!(commands.last(), Some(Command::SignOut)));
}

/// Closed one after another, quitting would wait a round trip for each of them.
#[tokio::test]
async fn closes_every_accounts_connections_together_on_quit() {
    let connector = Connector::new(|_| None);
    let sessions = sessions(&connector, &Handout::new([password()]));

    for id in ["me@example.com", "other@example.com"] {
        for lane in SessionLane::ALL {
            use_lane(&sessions, &account(id), lane)
                .await
                .expect("it opens");
        }
    }
    let mut goodbyes = connector
        .server
        .hold_commands(|command| matches!(command, Command::SignOut));
    let closing = tokio::spawn({
        let sessions = Arc::clone(&sessions);

        async move { sessions.close_all().await }
    });

    // Reached only if none of the six waits for another to end.
    goodbyes.reached_by(6).await;
    assert!(!closing.is_finished());
    goodbyes.release();
    closing.await.expect("no panic");
}
