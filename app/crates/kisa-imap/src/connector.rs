//! Opening sessions: connecting, encrypting, signing in, and what is agreed on after that.

use kisa_contracts::{MailServer, ServerSecurity};
use kisa_mail::Fut;
use kisa_mail::errors::MailError;
use kisa_mail::session::{ImapAuth, ImapConnectRequest, ImapConnector, ImapSession};
use kisa_net::{MailStream, Tls};

use crate::command::Command;
use crate::connection::Connection;
use crate::failure::{Failure, Refusal};
use crate::limits;
use crate::mailbox_name::NameEncoding;
use crate::namespace::Namespace;
use crate::response::Response;
use crate::session::Session;
use crate::sign_in::sign_in;
use crate::transport::Transport;
use crate::wire::tokens;

/// Opens sessions on real servers.
#[derive(Clone, Debug)]
pub struct NetImapConnector {
    tls: Tls,
}

impl NetImapConnector {
    pub fn new(tls: Tls) -> Self {
        Self { tls }
    }
}

impl ImapConnector for NetImapConnector {
    fn connect(
        &self,
        request: ImapConnectRequest,
    ) -> Fut<'_, Result<Box<dyn ImapSession>, MailError>> {
        Box::pin(async move {
            let account_id = request.account_id.clone();
            let opened = async {
                let stream = MailStream::connect(&self.tls, &request.server, limits::CONNECT)
                    .await
                    .map_err(|error| {
                        tracing::warn!(%error, "could not connect to the mail server");
                        Failure::Lost
                    })?;

                open_session(Box::new(stream), request).await
            }
            .await;

            opened
                .map(|session| Box::new(session) as Box<dyn ImapSession>)
                .map_err(|failure| failure.into_mail_error(&account_id, None))
        })
    }
}

/// Turns a connected stream into a session.
pub(crate) async fn open_session(
    transport: Box<dyn Transport>,
    request: ImapConnectRequest,
) -> Result<Session, Failure> {
    let ImapConnectRequest {
        account_id,
        auth,
        server,
    } = request;
    let mut connection = Connection::new(transport);

    let namespace = prepare(&mut connection, &auth, &server).await?;
    let expires_at = match auth {
        ImapAuth::OAuth { expires_at, .. } => Some(expires_at),
        ImapAuth::Password { .. } => None,
    };

    Ok(Session::new(account_id, connection, namespace, expires_at))
}

async fn prepare(
    connection: &mut Connection,
    auth: &ImapAuth,
    server: &MailServer,
) -> Result<Namespace, Failure> {
    let is_signed_in = connection.read_greeting().await?;

    if server.security == ServerSecurity::StartTls {
        encrypt(connection, is_signed_in).await?;
    }
    // Whatever the settings and the server said, nothing private goes out in the clear.
    if !connection.is_encrypted() {
        connection.close();
        return Err(Failure::Lost);
    }

    connection.ensure_capabilities().await?;
    let is_introduced = introduce(connection).await?;

    if !is_signed_in {
        // A server may offer more to an account than to a stranger, and says so at once or
        // when asked.
        connection.expect_capabilities();
        sign_in(connection, auth, (&server.host, server.port)).await?;
        connection.ensure_capabilities().await?;

        if !is_introduced {
            introduce(connection).await?;
        }
    }

    let namespace = read_namespace(connection).await?;

    enable(connection).await?;

    if connection.has("COMPRESS=DEFLATE") {
        connection.compress().await?;
    }

    Ok(namespace)
}

async fn encrypt(connection: &mut Connection, is_signed_in: bool) -> Result<(), Failure> {
    if !is_signed_in {
        connection.ensure_capabilities().await?;

        if connection.has("STARTTLS") {
            return match connection.start_tls().await {
                Err(Failure::Refused(_)) => Err(Failure::Lost),
                result => result,
            };
        }
    }

    // Someone on the way can hide STARTTLS from the list, or greet Kisa as signed in already,
    // which leaves no way to ask for it (RFC 9051, section 6.2.1).
    connection.close();
    Err(Failure::Lost)
}

/// Says which program this is (RFC 2971). `true` when the server answered in kind; one that did
/// not may listen only once the account is signed in.
async fn introduce(connection: &mut Connection) -> Result<bool, Failure> {
    if !connection.has("ID") {
        return Ok(true);
    }

    let mut is_answered = false;
    let command = Command::new("ID").word("(\"name\" \"Kisa\")");
    let introduced = connection
        .run_with(command, &mut |response| {
            if let Response::Data { name, values } = response
                && name.eq_ignore_ascii_case(b"ID")
            {
                let values = tokens(values).unwrap_or_default();
                let fields = values.first().and_then(|value| Some(value.list()?.len()));
                // A name and a version at least, each with its key.
                is_answered = fields.is_some_and(|count| count >= 4);
            }
            Ok(())
        })
        .await;

    allow_refusal(introduced)?;
    Ok(is_answered)
}

async fn read_namespace(connection: &mut Connection) -> Result<Namespace, Failure> {
    let mut namespace = Namespace::default();

    if !connection.has("NAMESPACE") {
        return Ok(namespace);
    }

    let asked = connection
        .run_with(Command::new("NAMESPACE"), &mut |response| {
            if let Response::Data { name, values } = response
                && name.eq_ignore_ascii_case(b"NAMESPACE")
                && let Ok(values) = tokens(values)
            {
                namespace = Namespace::read(&values);
            }
            Ok(())
        })
        .await;

    match asked {
        // Exchange accepts some sign-ins and turns the account away at its next command.
        Err(Failure::Refused(Refusal::NotConnected)) => Err(Failure::SignIn),
        asked => allow_refusal(asked).map(|()| namespace),
    }
}

/// Turns on what the server only does when asked (RFC 5161). Mailbox names stay in modified
/// UTF-7, except on a server that takes nothing but UTF-8.
async fn enable(connection: &mut Connection) -> Result<(), Failure> {
    let has_condstore = connection.has("CONDSTORE") || connection.has("QRESYNC");
    let is_utf8_only = connection.has("UTF8=ONLY");
    let is_second_revision = connection.has("IMAP4REV2") && !connection.has("IMAP4REV1");

    // iCloud says OK without naming what it enabled, so OK is taken as the answer. Without
    // ENABLE the first command that asks for a mod-sequence turns them on (RFC 7162).
    connection.has_condstore = has_condstore;

    if is_second_revision {
        connection.names = NameEncoding::Utf8;
    }
    if !connection.has("ENABLE") {
        return Ok(());
    }

    if has_condstore {
        let enabled = connection
            .run(Command::new("ENABLE").word("CONDSTORE"))
            .await;
        connection.has_condstore = enabled.is_ok();
        allow_refusal(enabled)?;
    }

    if is_utf8_only {
        connection
            .run(Command::new("ENABLE").word("UTF8=ACCEPT"))
            .await?;
        connection.names = NameEncoding::Utf8;
    }

    Ok(())
}

/// For what a session can do without.
fn allow_refusal(result: Result<(), Failure>) -> Result<(), Failure> {
    match result {
        Err(Failure::Refused(_) | Failure::Throttled { .. }) => Ok(()),
        result => result,
    }
}
