//! SMTP client that knows the exact moment a message was handed over.
//!
//! Kisa has its own because a lost connection means two different things. Before the server has
//! agreed to take the message (its reply to `DATA`), nothing was sent and trying again is safe.
//! After it, the message may have been delivered whether or not the server got to say so, and
//! nothing may send it again without asking the user. [`SmtpClient`] is the only thing to use
//! here; it opens one connection for each message and never repeats anything.

mod capabilities;
mod connection;
mod failure;
mod message;
mod reply;
mod session;

use kisa_mail::Fut;
use kisa_mail::errors::MailError;
use kisa_mail::smtp::{
    SmtpSendRequest, SmtpSendResult, SmtpSignIn, SmtpSignInRequest, SmtpTransport,
};
use kisa_net::Tls;

use crate::failure::{Failure, HandOver};
use crate::session::Session;

#[derive(Clone, Debug)]
pub struct SmtpClient {
    tls: Tls,
}

impl SmtpClient {
    pub fn new(tls: Tls) -> Self {
        Self { tls }
    }
}

impl SmtpTransport for SmtpClient {
    /// Runs in a task of its own, so dropping the future does not cut a message off halfway,
    /// which would leave its outcome unknown for no reason. Every step has a time limit, so the
    /// task ends. The runtime has to outlive it: quitting waits for the answer.
    fn send(&self, request: SmtpSendRequest) -> Fut<'_, Result<SmtpSendResult, MailError>> {
        Box::pin(async move {
            let account_id = request.account_id.clone();
            let sending = tokio::spawn(send(self.tls.clone(), request));
            sending.await.unwrap_or_else(|_| {
                // The task was lost, and with it how far the message got.
                Err(Failure::lost().into_error(account_id, HandOver::Done))
            })
        })
    }
}

impl SmtpSignIn for SmtpClient {
    /// Nothing can be lost by stopping, so dropping the future closes the connection.
    fn verify(&self, request: SmtpSignInRequest) -> Fut<'_, Result<(), MailError>> {
        Box::pin(async move {
            let signing_in = async {
                let mut session = Session::open(&self.tls, &request.server).await?;
                session.sign_in(&request.auth).await?;
                session.quit().await;
                Ok(())
            };
            signing_in.await.map_err(|failure: Failure| {
                failure.into_error(request.account_id, HandOver::NotYet)
            })
        })
    }
}

/// One message over one connection: connect, sign in, send, quit.
async fn send(tls: Tls, request: SmtpSendRequest) -> Result<SmtpSendResult, MailError> {
    let mut hand_over = HandOver::NotYet;
    let sending = async {
        let envelope = session::check_envelope(&request.envelope)?;
        let mut session = Session::open(&tls, &request.server).await?;
        session.sign_in(&request.auth).await?;
        let refused = session.send_envelope(&envelope, &request.message).await?;
        session
            .send_message(&request.message, &request.permit, &mut hand_over)
            .await?;
        session.quit().await;
        Ok(SmtpSendResult { refused })
    };
    sending
        .await
        .map_err(|failure: Failure| failure.into_error(request.account_id, hand_over))
}
