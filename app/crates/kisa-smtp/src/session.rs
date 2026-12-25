//! The conversation with an outgoing server, step by step.

use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use kisa_contracts::{MailServer, ServerSecurity};
use kisa_mail::session::ImapAuth;
use kisa_mail::smtp::{HandOverPermit, SmtpEnvelope};
use kisa_net::{MailStream, Tls};
use secrecy::ExposeSecret;
use tokio::time::Instant;
use zeroize::Zeroizing;

use crate::capabilities::Capabilities;
use crate::connection::Connection;
use crate::failure::{Failure, HandOver};
use crate::message::announced_size;
use crate::reply::Reply;

/// From the name lookup to the greeting, and again to the end of a STARTTLS handshake.
const SETUP: Duration = Duration::from_secs(30);

/// An address literal, which keeps the computer's name out of every message's `Received` header.
const CLIENT_NAME: &str = "[127.0.0.1]";

/// How many commands may wait for their replies at once, so that neither side's buffers fill up
/// while both are writing.
const PIPELINE: usize = 50;

/// How often a server may ask for more during a sign-in that has nothing more to give.
const MAX_CHALLENGES: usize = 3;

pub(crate) struct Session {
    connection: Connection,
    capabilities: Capabilities,
}

/// Trims the addresses and refuses any that could smuggle a command or an argument.
pub(crate) fn check_envelope(envelope: &SmtpEnvelope) -> Result<SmtpEnvelope, Failure> {
    let is_safe = |address: &str| !address.contains(['\r', '\n', '<', '>']);
    let from = envelope.from.trim();
    let to: Vec<String> = envelope.to.iter().map(|to| to.trim().to_owned()).collect();
    if to.is_empty() || !is_safe(from) || to.iter().any(|to| to.is_empty() || !is_safe(to)) {
        return Err(Failure::envelope(None));
    }
    Ok(SmtpEnvelope {
        from: from.to_owned(),
        to,
    })
}

impl Session {
    /// Connects and greets, over TLS in the end whatever the server's setting. A server that
    /// cannot do STARTTLS where it is set is given up on before anything private is said.
    pub(crate) async fn open(tls: &Tls, server: &MailServer) -> Result<Self, Failure> {
        let deadline = Instant::now() + SETUP;
        let stream = MailStream::connect(tls, server, SETUP)
            .await
            .map_err(|error| {
                tracing::warn!(%error, "could not connect to an SMTP server");
                Failure::lost()
            })?;
        let mut connection = Connection::new(stream);
        let greeting = connection.reply_by(deadline).await?;
        if greeting.code() != Some(220) {
            return Err(Failure::refused(greeting.code()));
        }

        if server.security == ServerSecurity::StartTls {
            // Asked for whether or not the server offers it: an offer made in plain text can be
            // removed on the way. What else this reply says is ignored for the same reason.
            let hello = greet(&mut connection, "EHLO").await?;
            expect_positive(&hello)?;
            connection.send(b"STARTTLS\r\n").await?;
            expect_positive(&connection.reply().await?)?;
            connection = connection.start_tls(deadline).await?;
        }

        let hello = greet(&mut connection, "EHLO").await?;
        let capabilities = if hello.is_positive() {
            Capabilities::read(&hello)
        } else if server.security == ServerSecurity::StartTls || hello.code() == Some(421) {
            return Err(Failure::refused(hello.code()));
        } else {
            expect_positive(&greet(&mut connection, "HELO").await?)?;
            Capabilities::default()
        };
        Ok(Self {
            connection,
            capabilities,
        })
    }

    pub(crate) async fn sign_in(&mut self, auth: &ImapAuth) -> Result<(), Failure> {
        if !self.connection.is_encrypted() {
            return Err(Failure::lost());
        }
        match auth {
            ImapAuth::OAuth {
                user, access_token, ..
            } => {
                let token = Zeroizing::new(format!(
                    "user={user}\u{1}auth=Bearer {}\u{1}\u{1}",
                    access_token.expose_secret()
                ));
                self.sign_in_at_once("XOAUTH2", &token).await
            }
            ImapAuth::Password { user, password } => {
                let password = password.expose_secret();
                if user.is_empty() || password.is_empty() {
                    return Err(Failure::sign_in());
                }
                if self.capabilities.auth_login && !self.capabilities.auth_plain {
                    return self.sign_in_by_login(user, password).await;
                }
                let token = Zeroizing::new(format!("\0{user}\0{password}"));
                self.sign_in_at_once("PLAIN", &token).await
            }
        }
    }

    async fn sign_in_at_once(&mut self, mechanism: &str, token: &str) -> Result<(), Failure> {
        let encoded = Zeroizing::new(STANDARD.encode(token));
        let command = Zeroizing::new(format!("AUTH {mechanism} {}\r\n", encoded.as_str()));
        self.connection.send(command.as_bytes()).await?;
        self.sign_in_verdict().await
    }

    async fn sign_in_by_login(&mut self, user: &str, password: &str) -> Result<(), Failure> {
        self.connection.send(b"AUTH LOGIN\r\n").await?;
        for answer in [user, password] {
            if self.connection.reply().await?.code() != Some(334) {
                return Err(Failure::sign_in());
            }
            let encoded = Zeroizing::new(STANDARD.encode(answer));
            let line = Zeroizing::new(format!("{}\r\n", encoded.as_str()));
            self.connection.send(line.as_bytes()).await?;
        }
        self.sign_in_verdict().await
    }

    /// XOAUTH2 explains a refusal in a challenge, and refuses only after an empty answer to it.
    async fn sign_in_verdict(&mut self) -> Result<(), Failure> {
        for _ in 0..MAX_CHALLENGES {
            let reply = self.connection.reply().await?;
            if reply.is_positive() {
                return Ok(());
            }
            if reply.code() != Some(334) {
                break;
            }
            self.connection.send(b"\r\n").await?;
        }
        Err(Failure::sign_in())
    }

    /// Names the sender and the recipients. Returns the recipients the server refused, and fails
    /// if it refused all of them. Nothing of the message is sent yet.
    pub(crate) async fn send_envelope(
        &mut self,
        envelope: &SmtpEnvelope,
        message: &[u8],
    ) -> Result<Vec<String>, Failure> {
        let is_ascii = envelope.from.is_ascii() && envelope.to.iter().all(|to| to.is_ascii());
        let mut mail = format!("MAIL FROM:<{}>", envelope.from);
        if self.capabilities.smtp_utf8 && !is_ascii {
            mail.push_str(" SMTPUTF8");
        }
        if self.capabilities.size {
            // Lets the server refuse a message that is too large before it is sent.
            mail.push_str(&format!(" SIZE={}", announced_size(message)));
        }
        mail.push_str("\r\n");

        let recipients = envelope.to.iter().map(|to| format!("RCPT TO:<{to}>\r\n"));
        let commands: Vec<String> = std::iter::once(mail).chain(recipients).collect();
        let at_once = if self.capabilities.pipelining {
            PIPELINE
        } else {
            1
        };

        let mut replies = Vec::with_capacity(commands.len());
        for batch in commands.chunks(at_once) {
            self.connection.send(batch.concat().as_bytes()).await?;
            for _ in batch {
                let reply = self.connection.reply().await?;
                if replies.is_empty() && !reply.is_positive() {
                    return Err(Failure::envelope(reply.code()));
                }
                // The server is closing the connection, whatever it answered before.
                if reply.code() == Some(421) {
                    return Err(Failure::refused(Some(421)));
                }
                replies.push(reply);
            }
        }

        let verdicts = || envelope.to.iter().zip(&replies[1..]);
        let refused: Vec<String> = verdicts()
            .filter(|(_, reply)| !reply.is_positive())
            .map(|(to, _)| to.clone())
            .collect();
        if refused.len() == envelope.to.len() {
            // One recipient to try again later is reason enough to keep the message.
            let codes = || replies[1..].iter().filter_map(Reply::code);
            let code = codes().find(|code| *code < 500).or(codes().next_back());
            return Err(Failure::recipients(code));
        }
        Ok(refused)
    }

    /// Sends the message, if `permit` allows it. `hand_over` changes the moment the server agrees to take it, before
    /// the first byte leaves.
    pub(crate) async fn send_message(
        &mut self,
        message: &[u8],
        permit: &HandOverPermit,
        hand_over: &mut HandOver,
    ) -> Result<(), Failure> {
        if !permit().await {
            return Err(Failure::lost());
        }

        self.connection.send(b"DATA\r\n").await?;
        let go_ahead = self.connection.reply().await?;
        // The right code is 354, but some servers say 250.
        if !go_ahead.is_positive() && !go_ahead.is_intermediate() {
            return Err(Failure::envelope(go_ahead.code()));
        }
        // A reply already waiting here could only be mistaken for the one about the message.
        self.connection.expect_quiet()?;

        *hand_over = HandOver::Done;
        let verdict = self.connection.send_message(message).await?;
        expect_positive(&verdict)
    }

    pub(crate) async fn quit(self) {
        self.connection.quit().await;
    }
}

async fn greet(connection: &mut Connection, verb: &str) -> Result<Reply, Failure> {
    let command = format!("{verb} {CLIENT_NAME}\r\n");
    connection.send(command.as_bytes()).await?;
    connection.reply().await
}

fn expect_positive(reply: &Reply) -> Result<(), Failure> {
    if reply.is_positive() {
        Ok(())
    } else {
        Err(Failure::refused(reply.code()))
    }
}
