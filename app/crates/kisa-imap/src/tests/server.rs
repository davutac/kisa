//! A mail server that answers from a script.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use kisa_contracts::{AccountId, MailServer, ServerSecurity};
use kisa_mail::Fut;
use kisa_mail::errors::MailError;
use kisa_mail::session::{ImapAuth, ImapConnectRequest};
use secrecy::SecretString;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, DuplexStream, ReadBuf};
use tokio::sync::{Notify, mpsc};
use tokio_util::sync::CancellationToken;

use crate::connector::open_session;
use crate::session::Session;
use crate::transport::{Stream, Transport, compressed};

pub const USER: &str = "ada@example.com";
pub const PASSWORD: &str = "correct horse";

/// Enough for most tests; `UIDPLUS`, `MOVE` and the like are added where they matter.
pub const PLAIN: &str = "IMAP4rev1 AUTH=PLAIN";

/// The UIDVALIDITY every mailbox has unless a script says otherwise.
pub const VALIDITY: u64 = 7;

/// Say nothing.
pub const SILENCE: &str = "";
/// Close the connection.
pub const HANG_UP: &str = "\0";

/// What to answer to commands that begin a certain way. In an answer `$` stands for the
/// command's tag.
struct Rule {
    command: &'static str,
    /// Used one after another; the last stays.
    answers: VecDeque<String>,
}

pub struct Server {
    capabilities: String,
    greeting: String,
    rules: Vec<Rule>,
    /// How many bytes fit into the connection at once.
    capacity: usize,
    security: ServerSecurity,
    /// What it says to a command that announces a literal.
    go_ahead: &'static str,
}

/// What a test sees of the server while it runs.
#[derive(Clone)]
pub struct Line {
    heard: Arc<Mutex<Vec<String>>>,
    news: Arc<Notify>,
    speech: mpsc::UnboundedSender<String>,
    ended: CancellationToken,
}

impl Line {
    /// The commands since the last call, without their tags. A literal is written `<text>`.
    pub fn heard(&self) -> Vec<String> {
        std::mem::take(&mut *self.heard.lock().expect("the log is not poisoned"))
    }

    /// Returns once the server has heard a command that begins with `command`.
    pub async fn hears(&self, command: &str) {
        loop {
            let news = self.news.notified();
            {
                let heard = self.heard.lock().expect("the log is not poisoned");
                if heard.iter().any(|line| line.starts_with(command)) {
                    return;
                }
            }
            news.await;
        }
    }

    /// Lets the server say something by itself.
    pub fn says(&self, text: &str) {
        self.speech.send(text.into()).expect("the server runs");
    }

    /// Returns once the connection is closed.
    pub async fn ends(&self) {
        self.ended.cancelled().await;
    }

    pub fn hangs_up(&self) {
        self.says(HANG_UP);
    }
}

impl Server {
    pub fn new(capabilities: &str) -> Self {
        Self {
            capabilities: capabilities.into(),
            greeting: "* OK ready\r\n".into(),
            rules: Vec::new(),
            capacity: 64 * 1024,
            security: ServerSecurity::Tls,
            go_ahead: "+ go ahead\r\n",
        }
    }

    pub fn greeting(mut self, greeting: &str) -> Self {
        self.greeting = greeting.into();
        self
    }

    pub fn capacity(mut self, capacity: usize) -> Self {
        self.capacity = capacity;
        self
    }

    pub fn start_tls(mut self) -> Self {
        self.security = ServerSecurity::StartTls;
        self
    }

    pub fn go_ahead(mut self, go_ahead: &'static str) -> Self {
        self.go_ahead = go_ahead;
        self
    }

    pub fn on(mut self, command: &'static str, answers: &[&str]) -> Self {
        self.rules.push(Rule {
            command,
            answers: answers.iter().map(|&answer| answer.into()).collect(),
        });
        self
    }

    /// Connects and signs in with a password. What that took is not in the log.
    pub async fn session(self) -> (Session, Line) {
        let (session, line) = self.connect(password()).await;
        line.heard();
        (session.expect("the session opens"), line)
    }

    pub async fn connect(self, auth: ImapAuth) -> (Result<Session, MailError>, Line) {
        let (client, server) = tokio::io::duplex(self.capacity);
        let request = ImapConnectRequest {
            account_id: account(),
            auth,
            server: MailServer {
                host: "mail.example.com".into(),
                port: 993,
                security: self.security,
            },
        };
        let client = Pipe {
            stream: client,
            is_encrypted: self.security == ServerSecurity::Tls,
        };
        let line = self.serve(Box::new(server));
        let session = open_session(Box::new(client), request)
            .await
            .map_err(|failure| failure.into_mail_error(&account(), None));

        (session, line)
    }

    /// Runs on `stream` until the client leaves.
    pub fn serve(self, stream: Box<dyn Stream>) -> Line {
        let (speech, said) = mpsc::unbounded_channel();
        let line = Line {
            heard: Arc::default(),
            news: Arc::default(),
            speech,
            ended: CancellationToken::new(),
        };
        let (server, ended) = (line.clone(), line.ended.clone().drop_guard());
        tokio::spawn(async move {
            self.run(stream, server, said).await;
            drop(ended);
        });

        line
    }

    async fn run(
        mut self,
        mut stream: Box<dyn Stream>,
        line: Line,
        mut said: mpsc::UnboundedReceiver<String>,
    ) {
        let mut received = Vec::new();
        let mut tag = String::new();

        if !say(&mut stream, &self.greeting).await {
            return;
        }

        loop {
            let command = tokio::select! {
                command = read_command(&mut stream, &mut received, self.go_ahead) => command,
                Some(text) = said.recv() => {
                    if !say(&mut stream, &text).await {
                        return;
                    }
                    continue;
                }
            };
            let Some(command) = command else {
                return;
            };
            // `DONE` and answers in a dialog have no tag and belong to the command before.
            let command = match command.split_once(' ') {
                Some((first, rest)) if first.starts_with('K') => {
                    tag = first.into();
                    rest.to_owned()
                }
                _ => command,
            };

            line.heard
                .lock()
                .expect("the log is not poisoned")
                .push(command.clone());
            line.news.notify_waiters();

            let answer = self.answer(&command).replace('$', &tag);

            if !say(&mut stream, &answer).await {
                return;
            }
            if command == "COMPRESS DEFLATE" && answer.contains("OK") {
                stream = compressed(stream, std::mem::take(&mut received));
            }
        }
    }

    fn answer(&mut self, command: &str) -> String {
        let rule = self
            .rules
            .iter_mut()
            .find(|rule| command.starts_with(rule.command));

        if let Some(rule) = rule {
            let answer = rule.answers.pop_front().unwrap_or_default();
            if rule.answers.is_empty() {
                rule.answers.push_back(answer.clone());
            }
            return answer;
        }

        match command.split(' ').next().unwrap_or_default() {
            "CAPABILITY" => format!("* CAPABILITY {}\r\n$ OK\r\n", self.capabilities),
            "SELECT" | "EXAMINE" => selected(VALIDITY),
            "AUTHENTICATE" => "+ \r\n".into(),
            "IDLE" => "+ idling\r\n".into(),
            "LOGOUT" => "* BYE see you\r\n$ OK\r\n".into(),
            _ => "$ OK\r\n".into(),
        }
    }
}

/// The answer to a `SELECT` of a mailbox with three messages.
pub fn selected(uid_validity: u64) -> String {
    format!(
        "* FLAGS (\\Seen \\Deleted)\r\n* 3 EXISTS\r\n* OK [UIDVALIDITY {uid_validity}] ok\r\n\
         * OK [PERMANENTFLAGS (\\Seen \\Flagged \\Deleted \\*)] ok\r\n$ OK [READ-WRITE] done\r\n"
    )
}

pub fn account() -> AccountId {
    AccountId::new("ada@example.com").expect("an account id")
}

pub fn password() -> ImapAuth {
    ImapAuth::Password {
        user: USER.into(),
        password: SecretString::from(PASSWORD),
    }
}

/// `false` when the script closes the connection or the client did.
async fn say(stream: &mut Box<dyn Stream>, text: &str) -> bool {
    text != HANG_UP
        && stream.write_all(text.as_bytes()).await.is_ok()
        && stream.flush().await.is_ok()
}

/// The next command with its literals, taking up what `received` holds. Losing the race against
/// something the server says loses nothing: what was read stays in `received`.
async fn read_command(
    stream: &mut Box<dyn Stream>,
    received: &mut Vec<u8>,
    go_ahead: &str,
) -> Option<String> {
    loop {
        if let Some((command, end)) = take_command(received) {
            received.drain(..end);
            return Some(command);
        }

        if waits_for_go_ahead(received) {
            // Marked as answered by turning it into the kind that needs none.
            let at = received.len() - 3;
            received.insert(at, b'+');
            let tag = received.split(|&byte| byte == b' ').next()?;
            let go_ahead = go_ahead.replace('$', &String::from_utf8_lossy(tag));
            stream.write_all(go_ahead.as_bytes()).await.ok()?;
            continue;
        }

        let mut chunk = [0; 4096];
        let mut chunk = ReadBuf::new(&mut chunk);
        let count = stream.read_buf(&mut chunk).await.ok()?;
        if count == 0 {
            return None;
        }
        received.extend_from_slice(chunk.filled());
    }
}

fn waits_for_go_ahead(received: &[u8]) -> bool {
    received.ends_with(b"}\r\n")
        && !received.ends_with(b"+}\r\n")
        && take_command(received).is_none()
}

fn take_command(received: &[u8]) -> Option<(String, usize)> {
    let mut command = String::new();
    let mut at = 0;

    loop {
        let end = at + received[at..].windows(2).position(|pair| pair == b"\r\n")?;
        let line = std::str::from_utf8(&received[at..end]).expect("commands are text");
        at = end + 2;

        let literal = line
            .strip_suffix('}')
            .and_then(|line| line.rsplit_once('{'));
        let Some((before, length)) = literal else {
            command.push_str(line);
            return Some((command, at));
        };

        let length: usize = length.trim_end_matches('+').parse().expect("a length");
        let text = received.get(at..at + length)?;
        command.push_str(before);
        command.push_str(&format!("<{}>", String::from_utf8_lossy(text)));
        at += length;
    }
}

/// The client's end of an in-memory connection.
struct Pipe {
    stream: DuplexStream,
    is_encrypted: bool,
}

impl Transport for Pipe {
    fn is_encrypted(&self) -> bool {
        self.is_encrypted
    }

    fn start_tls(mut self: Box<Self>) -> Fut<'static, Option<Box<dyn Transport>>> {
        self.is_encrypted = true;
        Box::pin(std::future::ready(Some(self as Box<dyn Transport>)))
    }
}

impl tokio::io::AsyncRead for Pipe {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        context: &mut std::task::Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.stream).poll_read(context, buffer)
    }
}

impl tokio::io::AsyncWrite for Pipe {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        context: &mut std::task::Context<'_>,
        bytes: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        std::pin::Pin::new(&mut self.stream).poll_write(context, bytes)
    }

    fn poll_flush(
        mut self: std::pin::Pin<&mut Self>,
        context: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.stream).poll_flush(context)
    }

    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        context: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.stream).poll_shutdown(context)
    }
}
