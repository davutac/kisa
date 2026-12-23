//! The ports the engine connects and sends through.

use std::collections::BTreeMap;
use std::sync::Arc;

use kisa_mail::ids::AccountId;
use kisa_mail::session::{ImapAuth, ImapConnectRequest, ImapConnector, ImapSession};
use kisa_mail::smtp::{
    SmtpSendRequest, SmtpSendResult, SmtpSignIn, SmtpSignInRequest, SmtpTransport,
};
use kisa_mail::{Fut, MailError};

use super::session::sign_in_refused;
use super::{Command, Failure, MemoryServer, Message, Service, now};

/// The servers of several accounts, as the engine's IMAP and SMTP ports.
///
/// Neither port opens a socket, and neither looks at the sign-in it is handed. A sent message is
/// delivered to nobody: the account's server is given it, since a provider that files sent mail
/// itself files what its SMTP server accepted. Clones are the same servers.
#[derive(Clone)]
pub struct MemoryServers {
    servers: Arc<BTreeMap<AccountId, MemoryServer>>,
}

impl MemoryServers {
    pub fn new(servers: impl IntoIterator<Item = MemoryServer>) -> Self {
        let servers = servers
            .into_iter()
            .map(|server| (server.account_id().clone(), server))
            .collect();

        Self {
            servers: Arc::new(servers),
        }
    }

    pub fn of(&self, account_id: &AccountId) -> Option<&MemoryServer> {
        self.servers.get(account_id)
    }

    fn find(&self, account_id: &AccountId) -> Result<&MemoryServer, MailError> {
        self.of(account_id).ok_or_else(|| MailError::Auth {
            account_id: account_id.clone(),
            message: "Demo mode has no such account".to_owned(),
        })
    }
}

impl ImapConnector for MemoryServers {
    fn connect(
        &self,
        request: ImapConnectRequest,
    ) -> Fut<'_, Result<Box<dyn ImapSession>, MailError>> {
        Box::pin(async move {
            let server = self.find(&request.account_id)?;
            sign_in(server, Service::Imap, request.auth).await?;

            Ok(Box::new(server.session()) as Box<dyn ImapSession>)
        })
    }
}

impl SmtpSignIn for MemoryServers {
    fn verify(&self, request: SmtpSignInRequest) -> Fut<'_, Result<(), MailError>> {
        Box::pin(async move {
            let server = self.find(&request.account_id)?;

            sign_in(server, Service::Smtp, request.auth).await
        })
    }
}

impl SmtpTransport for MemoryServers {
    fn send(&self, request: SmtpSendRequest) -> Fut<'_, Result<SmtpSendResult, MailError>> {
        Box::pin(async move {
            let server = self.find(&request.account_id)?;
            sign_in(server, Service::Smtp, request.auth).await?;
            let account_id = request.account_id;
            let command = Command::Send {
                envelope: request.envelope.clone(),
                message: Arc::clone(&request.message),
            };

            let is_answer_lost = match server.admit(&command).await {
                None => false,
                Some(Failure::AnswerLost) => true,
                Some(Failure::DroppedAfter(_)) => return Err(unknown(account_id)),
                Some(Failure::Refused | Failure::MailboxMissing) => {
                    return Err(rejected(account_id, "The mail server refused this message"));
                }
                Some(failure) => return Err(not_sent(account_id, failure)),
            };

            let mut state = server.lock();
            let (refused, taken): (Vec<_>, Vec<_>) = request
                .envelope
                .to
                .into_iter()
                .partition(|recipient| state.refused_recipients.contains(recipient));

            if taken.is_empty() {
                return Err(rejected(
                    account_id,
                    "The mail server refused every recipient",
                ));
            }

            state.accept_sent(Message::parse(&request.message), now());
            state.record(&command);

            if is_answer_lost {
                return Err(unknown(account_id));
            }

            Ok(SmtpSendResult { refused })
        })
    }
}

async fn sign_in(server: &MemoryServer, service: Service, auth: ImapAuth) -> Result<(), MailError> {
    let command = Command::SignIn { auth, service };

    if let Some(failure) = server.admit(&command).await {
        return Err(not_sent(server.account_id().clone(), failure));
    }

    server.lock().record(&command);

    Ok(())
}

/// A failure before any mail was handed over, in the words of the real adapters.
fn not_sent(account_id: AccountId, failure: Failure) -> MailError {
    match failure {
        Failure::SignInRefused | Failure::Refused | Failure::MailboxMissing => {
            sign_in_refused(account_id)
        }
        Failure::Throttled { retry_after } => MailError::Throttled {
            account_id,
            message: "The mail server can't take the message right now".to_owned(),
            retry_after,
        },
        Failure::Dropped | Failure::DroppedAfter(_) | Failure::AnswerLost => {
            MailError::Connection {
                account_id,
                message: "Could not reach the mail server".to_owned(),
            }
        }
    }
}

fn rejected(account_id: AccountId, message: &str) -> MailError {
    MailError::SendRejected {
        account_id,
        message: message.to_owned(),
    }
}

fn unknown(account_id: AccountId) -> MailError {
    MailError::SendUnknown {
        account_id,
        message: "The connection dropped while sending, so the message may have been delivered. \
                  Check Sent before sending it again."
            .to_owned(),
    }
}
