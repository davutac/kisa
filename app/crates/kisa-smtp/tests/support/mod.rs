//! A loopback SMTP server over TLS that speaks just enough of RFC 5321, and misbehaves on
//! request at any step.

#![allow(clippy::unwrap_used, dead_code)]

use std::sync::{Arc, Mutex};

use kisa_contracts::{MailServer, ServerSecurity};
use kisa_mail::ids::AccountId;
use kisa_mail::session::ImapAuth;
use kisa_mail::smtp::{SmtpEnvelope, SmtpSendRequest};
use kisa_net::test_support::{TestAuthority, TestCertificate, TestTlsServer};
use kisa_smtp::SmtpClient;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;

/// Where in the conversation the server is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    Greeting,
    Ehlo,
    Helo,
    StartTls,
    Auth,
    /// A line of a sign-in after the `AUTH` command.
    AuthAnswer,
    Mail,
    Rcpt(&'static str),
    Data,
    /// The first bytes of the message have arrived.
    Body,
    /// The dot that ends the message has arrived.
    End,
}

#[derive(Clone, Copy, Debug)]
pub enum Act {
    /// Sends exactly this, which need not be a whole reply, and goes on.
    Say(&'static str),
    /// Sends exactly this and closes the connection.
    SayAndClose(&'static str),
    Close,
    /// Says nothing more, keeping the connection open.
    FallSilent,
    /// Waits for [`FakeServer::release`] before answering as usual.
    Hold,
    /// Sends this over and over until the client hangs up.
    Flood(&'static str),
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Received {
    pub from: String,
    pub to: Vec<String>,
    pub data: String,
}

#[derive(Default)]
struct Log {
    connections: usize,
    commands: Vec<String>,
    received: Vec<Received>,
}

pub struct FakeServer {
    pub address: MailServer,
    log: Arc<Mutex<Log>>,
    signals: Arc<Signals>,
}

#[derive(Default)]
struct Signals {
    /// The server acted on a `FallSilent` or a `Hold`.
    reached: Notify,
    released: Notify,
    closed: Notify,
}

pub struct Behaviour {
    pub security: ServerSecurity,
    /// The EHLO reply after its first line.
    pub extensions: &'static [&'static str],
    pub acts: Vec<(At, Act)>,
}

impl Default for Behaviour {
    fn default() -> Self {
        Self {
            security: ServerSecurity::Tls,
            extensions: &["AUTH PLAIN LOGIN XOAUTH2"],
            acts: Vec::new(),
        }
    }
}

pub fn acting(at: At, act: Act) -> Behaviour {
    Behaviour {
        acts: vec![(at, act)],
        ..Behaviour::default()
    }
}

/// What to do after an answer.
#[derive(PartialEq, Eq)]
enum Next {
    GoOn,
    Close,
}

impl FakeServer {
    pub async fn start(behaviour: Behaviour) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = MailServer {
            host: "127.0.0.1".into(),
            port: listener.local_addr().unwrap().port(),
            security: behaviour.security,
        };
        let log = Arc::new(Mutex::new(Log::default()));
        let signals = Arc::new(Signals::default());
        let shared = Arc::new(Shared {
            behaviour,
            log: log.clone(),
            signals: signals.clone(),
            tls: TestAuthority::new(1).server("127.0.0.1", TestCertificate::Valid),
        });
        tokio::spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                shared.log.lock().unwrap().connections += 1;
                let shared = shared.clone();
                tokio::spawn(async move {
                    shared.serve(tcp).await;
                    shared.signals.closed.notify_one();
                });
            }
        });
        Self {
            address,
            log,
            signals,
        }
    }

    pub fn connections(&self) -> usize {
        self.log.lock().unwrap().connections
    }

    /// Every command line received, sign-in lines included.
    pub fn commands(&self) -> Vec<String> {
        self.log.lock().unwrap().commands.clone()
    }

    /// Messages whose end arrived, whatever was answered.
    pub fn received(&self) -> Vec<Received> {
        self.log.lock().unwrap().received.clone()
    }

    pub async fn reached(&self) {
        self.signals.reached.notified().await;
    }

    pub fn release(&self) {
        self.signals.released.notify_one();
    }

    /// The server is done with a connection.
    pub async fn closed(&self) {
        self.signals.closed.notified().await;
    }
}

struct Shared {
    behaviour: Behaviour,
    log: Arc<Mutex<Log>>,
    signals: Arc<Signals>,
    tls: TestTlsServer,
}

impl Shared {
    async fn serve(&self, tcp: TcpStream) {
        if self.behaviour.security == ServerSecurity::Tls {
            if let Ok(stream) = self.tls.accept(tcp).await {
                self.talk(&mut Lines::new(stream), true).await;
            }
            return;
        }
        let mut plain = Lines::new(tcp);
        if self.talk(&mut plain, true).await == Next::GoOn
            && let Ok(stream) = self.tls.accept(plain.stream).await
        {
            self.talk(&mut Lines::new(stream), false).await;
        }
    }

    /// Returns `GoOn` only when the client asked for STARTTLS and may have it.
    async fn talk<S: AsyncRead + AsyncWrite + Unpin>(
        &self,
        lines: &mut Lines<S>,
        greets: bool,
    ) -> Next {
        if greets
            && self
                .answer(lines, At::Greeting, "220 localhost ESMTP")
                .await
                == Next::Close
        {
            return Next::Close;
        }
        let mut message = Received {
            from: String::new(),
            to: Vec::new(),
            data: String::new(),
        };
        let mut signing_in = false;
        while let Some(line) = lines.next().await {
            self.log.lock().unwrap().commands.push(line.clone());
            if signing_in {
                let next = self.answer(lines, At::AuthAnswer, "235 2.7.0 OK").await;
                if next == Next::Close {
                    return next;
                }
                continue;
            }
            let verb = line.get(..4).unwrap_or(&line).to_ascii_uppercase();
            let next = match verb.as_str() {
                "EHLO" => {
                    let mut reply = "250-localhost".to_owned();
                    for extension in self.behaviour.extensions {
                        reply.push_str(&format!("\r\n250-{extension}"));
                    }
                    reply.push_str("\r\n250 HELP");
                    self.answer(lines, At::Ehlo, &reply).await
                }
                "HELO" => self.answer(lines, At::Helo, "250 localhost").await,
                "STAR" => {
                    let next = self.answer(lines, At::StartTls, "220 Go ahead").await;
                    return next;
                }
                "AUTH" => {
                    // Only a scripted challenge makes later lines part of the sign-in.
                    signing_in = self.acts(At::AuthAnswer).next().is_some();
                    self.answer(lines, At::Auth, "235 2.7.0 OK").await
                }
                "MAIL" => {
                    message.from = address_in(&line);
                    signing_in = false;
                    self.answer(lines, At::Mail, "250 2.1.0 OK").await
                }
                "RCPT" => {
                    let recipient = address_in(&line);
                    let act = self.behaviour.acts.iter().find_map(|(at, act)| match at {
                        At::Rcpt(address) if *address == recipient => Some(*act),
                        _ => None,
                    });
                    if act.is_none() {
                        message.to.push(recipient);
                    }
                    self.act(lines, act, "250 2.1.5 OK").await
                }
                "DATA" => {
                    let mut next = self.answer(lines, At::Data, "354 Go ahead").await;
                    if next == Next::GoOn {
                        next = self.receive(lines, &mut message).await;
                    }
                    next
                }
                "QUIT" => return Next::Close,
                _ => self.act(lines, None, "502 5.5.2 Not implemented").await,
            };
            if next == Next::Close {
                return next;
            }
        }
        Next::Close
    }

    async fn receive<S: AsyncRead + AsyncWrite + Unpin>(
        &self,
        lines: &mut Lines<S>,
        message: &mut Received,
    ) -> Next {
        let mut data = Vec::new();
        let mut started = false;
        while let Some(line) = lines.next().await {
            if !started {
                started = true;
                let act = self.acts(At::Body).next();
                if act.is_some() && self.act(lines, act, "").await == Next::Close {
                    return Next::Close;
                }
            }
            if line != "." {
                data.push(line.strip_prefix('.').unwrap_or(&line).to_owned());
                continue;
            }
            message.data = data.join("\r\n");
            self.log.lock().unwrap().received.push(message.clone());
            return self.answer(lines, At::End, "250 2.0.0 OK").await;
        }
        Next::Close
    }

    fn acts(&self, at: At) -> impl Iterator<Item = Act> {
        self.behaviour
            .acts
            .iter()
            .filter(move |(when, _)| *when == at)
            .map(|(_, act)| *act)
    }

    async fn answer<S: AsyncRead + AsyncWrite + Unpin>(
        &self,
        lines: &mut Lines<S>,
        at: At,
        usual: &str,
    ) -> Next {
        // Several acts for one step are for its first, second, and later occurrences.
        let occurrence = lines.count(at);
        let acts: Vec<Act> = self.acts(at).collect();
        let act = acts.get(occurrence).or(acts.last()).copied();
        self.act(lines, act, usual).await
    }

    async fn act<S: AsyncRead + AsyncWrite + Unpin>(
        &self,
        lines: &mut Lines<S>,
        act: Option<Act>,
        usual: &str,
    ) -> Next {
        // Writes fail once the client has hung up, which the next read finds out.
        match act {
            None => lines.say(&format!("{usual}\r\n")).await,
            Some(Act::Say(text)) => lines.say(text).await,
            Some(Act::SayAndClose(text)) => {
                lines.say(text).await;
                // A connection closed with something in it unread breaks. Windows then takes what
                // was said from a client that has not read it yet, who can only answer that it does
                // not know. So servers hear a client out first, and there this one does too.
                #[cfg(windows)]
                lines.hear_out().await;
                return Next::Close;
            }
            Some(Act::Close) => return Next::Close,
            Some(Act::FallSilent) => {
                self.signals.reached.notify_one();
                std::future::pending::<()>().await;
            }
            Some(Act::Hold) => {
                self.signals.reached.notify_one();
                self.signals.released.notified().await;
                lines.say(&format!("{usual}\r\n")).await;
            }
            Some(Act::Flood(text)) => while lines.try_say(&text.repeat(1024)).await {},
        }
        Next::GoOn
    }
}

struct Lines<S> {
    stream: S,
    bytes: Vec<u8>,
    seen: Vec<At>,
}

impl<S: AsyncRead + AsyncWrite + Unpin> Lines<S> {
    fn new(stream: S) -> Self {
        Self {
            stream,
            bytes: Vec::new(),
            seen: Vec::new(),
        }
    }

    /// How often a step came before now.
    fn count(&mut self, at: At) -> usize {
        self.seen.push(at);
        self.seen.iter().filter(|seen| **seen == at).count() - 1
    }

    async fn next(&mut self) -> Option<String> {
        loop {
            if let Some(end) = self.bytes.windows(2).position(|pair| pair == b"\r\n") {
                let line: Vec<u8> = self.bytes.drain(..end + 2).collect();
                return Some(String::from_utf8(line[..end].to_vec()).unwrap());
            }
            let mut chunk = [0; 16 * 1024];
            match self.stream.read(&mut chunk).await {
                Ok(length) if length > 0 => self.bytes.extend_from_slice(&chunk[..length]),
                _ => return None,
            }
        }
    }

    /// Says that nothing more will come, and reads until the client leaves.
    #[cfg(windows)]
    async fn hear_out(&mut self) {
        let _ = self.stream.shutdown().await;
        let mut chunk = [0; 16 * 1024];
        while matches!(self.stream.read(&mut chunk).await, Ok(length) if length > 0) {}
    }

    async fn say(&mut self, text: &str) {
        self.try_say(text).await;
    }

    async fn try_say(&mut self, text: &str) -> bool {
        self.stream.write_all(text.as_bytes()).await.is_ok() && self.stream.flush().await.is_ok()
    }
}

fn address_in(line: &str) -> String {
    let rest = line.split_once('<').map_or("", |(_, rest)| rest);
    rest.split_once('>')
        .map_or("", |(address, _)| address)
        .to_owned()
}

pub fn client() -> SmtpClient {
    SmtpClient::new(TestAuthority::new(1).client())
}

pub fn password() -> ImapAuth {
    ImapAuth::Password {
        user: "person@example.com".into(),
        password: "app-password".to_owned().into(),
    }
}

pub fn token() -> ImapAuth {
    ImapAuth::OAuth {
        user: "person@example.com".into(),
        access_token: "access-token".to_owned().into(),
        expires_at: i64::MAX,
    }
}

pub fn request(server: &FakeServer, to: &[&str]) -> SmtpSendRequest {
    SmtpSendRequest {
        account_id: AccountId::new("person@example.com").unwrap(),
        auth: password(),
        envelope: SmtpEnvelope {
            from: "person@example.com".into(),
            to: to.iter().map(|to| (*to).to_owned()).collect(),
        },
        message: Arc::from(&b"Subject: Hello\r\n\r\nHi there\r\n"[..]),
        permit: Arc::new(|| Box::pin(async { true })),
        server: server.address.clone(),
    }
}
