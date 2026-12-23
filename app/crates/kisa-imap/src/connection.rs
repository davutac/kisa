//! One connection: sending a command, and reading everything up to its answer.
//!
//! The server may say anything at any moment, so every response goes through
//! [`Connection::accept`], which keeps what is known about the connection and the selected
//! mailbox current whatever command happens to run.

use std::collections::HashSet;
use std::time::Duration;

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::time::timeout;
use zeroize::Zeroizing;

use crate::command::{Command, Part};
use crate::failure::Failure;
use crate::framing::FrameDecoder;
use crate::limits;
use crate::mailbox_name::NameEncoding;
use crate::response::{Reply, Response, Status};
use crate::transport::{Stream, Transport, compressed};
use crate::wire::{Token, tokens};

/// Bytes read at once.
const CHUNK: usize = 16 * 1024;

/// Bytes written at once, each time with a new wait for the server to take them.
const WRITE_CHUNK: usize = 64 * 1024;

/// The longest literal a server with `LITERAL-` takes without being asked (RFC 7888).
const SHORT_LITERAL: usize = 4096;

/// More names than any server has capabilities.
const MAX_CAPABILITIES: usize = 1000;

/// The mailbox the server has selected on this connection.
#[derive(Clone, Debug, Default)]
pub(crate) struct Selected {
    pub path: String,
    pub is_read_only: bool,
    pub uid_validity: Option<u64>,
    /// How many messages it holds, kept current by what the server reports.
    pub exists: u32,
    /// The server keeps no mod-sequences for it.
    pub has_no_modseq: bool,
    /// The flags that can be set for good; `None` when the server did not say.
    pub permanent_flags: Option<Vec<String>>,
}

enum Link {
    /// Nothing is wrapped around the stream, so it can still be encrypted.
    Bare(Box<dyn Transport>),
    Compressed(Box<dyn Stream>),
    Gone,
}

pub(crate) struct Connection {
    link: Link,
    frames: FrameDecoder,
    chunk: Vec<u8>,
    last_tag: u64,
    /// A command was begun and its end not seen. Set before the first byte is written, so a
    /// caller that stops waiting in the middle leaves it set: nobody can say then what the
    /// server did, or whose answer comes next.
    is_busy: bool,
    is_leaving: bool,
    /// In upper case.
    capabilities: HashSet<String>,
    /// The server told its capabilities since something happened that may have changed them.
    knows_capabilities: bool,
    pub selected: Option<Selected>,
    pub names: NameEncoding,
    /// Mod-sequences may be asked for.
    pub has_condstore: bool,
    /// The server turned IDLE down, whatever its capabilities say.
    pub refuses_idle: bool,
}

/// What one response means for the command under way.
pub(crate) enum Step {
    /// The server waits for more of the command.
    Continue(Vec<u8>),
    /// The command ended.
    Done(Result<(), Failure>),
    /// Something else.
    Other,
}

/// Reads responses to a command. An error it returns becomes the command's, once the command
/// has ended.
pub(crate) type OnResponse<'a> = dyn FnMut(&Response<'_>) -> Result<(), Failure> + Send + 'a;

/// Answers a server's challenge, or not.
type OnChallenge<'a> = dyn FnMut(&[u8]) -> Option<Zeroizing<Vec<u8>>> + Send + 'a;

impl Connection {
    pub fn new(transport: Box<dyn Transport>) -> Self {
        Self {
            link: Link::Bare(transport),
            frames: FrameDecoder::default(),
            chunk: vec![0; CHUNK],
            last_tag: 0,
            is_busy: false,
            is_leaving: false,
            capabilities: HashSet::new(),
            knows_capabilities: false,
            selected: None,
            names: NameEncoding::default(),
            has_condstore: false,
            refuses_idle: false,
        }
    }

    pub fn is_usable(&self) -> bool {
        !self.is_busy && !matches!(self.link, Link::Gone)
    }

    /// Gives the connection up. The stream closes when it is dropped here.
    pub fn close(&mut self) {
        self.link = Link::Gone;
        self.selected = None;
    }

    pub fn capabilities(&self) -> &HashSet<String> {
        &self.capabilities
    }

    pub fn has(&self, capability: &str) -> bool {
        self.capabilities.contains(capability)
    }

    pub fn is_encrypted(&self) -> bool {
        match &self.link {
            Link::Bare(transport) => transport.is_encrypted(),
            Link::Compressed(_) => true,
            Link::Gone => false,
        }
    }

    /// Reads the line a server opens with. `true` when it already knows the account.
    pub async fn read_greeting(&mut self) -> Result<bool, Failure> {
        let reading = async {
            loop {
                let frame = self.next_frame().await?;

                if let Ok(Response::Status(reply)) = Response::read(&frame) {
                    self.learn_capabilities(&reply);

                    return match reply.status {
                        Status::Ok => Ok(false),
                        Status::PreAuth => Ok(true),
                        Status::No | Status::Bad | Status::Bye => Err(Failure::Lost),
                    };
                }
            }
        };
        let greeting = timeout(limits::GREETING, reading)
            .await
            .unwrap_or(Err(Failure::Lost));

        self.close_on(greeting)
    }

    /// Runs a command whose answer is only that it worked.
    pub async fn run(&mut self, command: Command<'_>) -> Result<(), Failure> {
        self.run_with(command, &mut |_| Ok(())).await
    }

    /// Runs a command and shows `on_response` every response until it has ended, the tagged one
    /// included.
    pub async fn run_with(
        &mut self,
        command: Command<'_>,
        on_response: &mut OnResponse<'_>,
    ) -> Result<(), Failure> {
        self.converse(command, on_response, &mut |_| None).await
    }

    /// Runs a command in which the server asks and `on_challenge` answers.
    pub async fn run_dialog(
        &mut self,
        command: Command<'_>,
        on_challenge: &mut OnChallenge<'_>,
    ) -> Result<(), Failure> {
        self.converse(command, &mut |_| Ok(()), on_challenge).await
    }

    async fn converse(
        &mut self,
        command: Command<'_>,
        on_response: &mut OnResponse<'_>,
        on_challenge: &mut OnChallenge<'_>,
    ) -> Result<(), Failure> {
        let tag = self.begin()?;
        let mut unread = Ok(());

        let ended = async {
            let mut keep_first = |response: &Response<'_>| {
                if unread.is_ok() {
                    unread = on_response(response);
                }
                Ok(())
            };

            if let Some(refusal) = self.send(&tag, command, &mut keep_first).await? {
                return Ok(Err(refusal));
            }

            loop {
                match self.step(&tag, &mut keep_first).await? {
                    Step::Continue(challenge) => {
                        if let Some(mut answer) = on_challenge(&challenge) {
                            answer.extend_from_slice(b"\r\n");
                            self.write(&answer).await?;
                            self.flush().await?;
                        }
                    }
                    Step::Done(result) => return Ok(result),
                    Step::Other => {}
                }
            }
        }
        .await;

        self.close_on(ended)?.and(unread)
    }

    /// Takes the connection for one command and names it.
    pub fn begin(&mut self) -> Result<String, Failure> {
        if !self.is_usable() {
            return Err(Failure::Lost);
        }

        self.is_busy = true;
        self.last_tag += 1;
        Ok(format!("K{}", self.last_tag))
    }

    /// Nothing sensible can follow a failure to read or write, so it ends the connection.
    pub fn close_on<T>(&mut self, result: Result<T, Failure>) -> Result<T, Failure> {
        if result.is_err() {
            self.close();
        }

        result
    }

    /// Writes a command. `Some` when the server refused it before it was whole.
    async fn send(
        &mut self,
        tag: &str,
        command: Command<'_>,
        on_response: &mut OnResponse<'_>,
    ) -> Result<Option<Failure>, Failure> {
        let mut line = Zeroizing::new(format!("{tag} ").into_bytes());

        for part in command.into_parts() {
            let (literal, is_binary) = match &part {
                Part::Text(text) => {
                    line.extend_from_slice(text);
                    continue;
                }
                Part::Literal(bytes) => (bytes.as_slice(), false),
                Part::Message { bytes, is_binary } => (*bytes, *is_binary),
            };
            let goes_at_once =
                self.has("LITERAL+") || (self.has("LITERAL-") && literal.len() <= SHORT_LITERAL);
            let prefix = if is_binary { "~" } else { "" };
            let plus = if goes_at_once { "+" } else { "" };

            line.extend_from_slice(format!("{prefix}{{{}{plus}}}\r\n", literal.len()).as_bytes());

            if !goes_at_once {
                self.write(&line).await?;
                self.flush().await?;
                line.clear();

                if let Some(refusal) = self.await_go_ahead(tag, on_response).await? {
                    return Ok(Some(refusal));
                }
            }

            if literal.len() > WRITE_CHUNK {
                self.write(&line).await?;
                line.clear();
                self.write(literal).await?;
            } else {
                line.extend_from_slice(literal);
            }
        }

        line.extend_from_slice(b"\r\n");
        self.write(&line).await?;
        self.flush().await?;
        Ok(None)
    }

    async fn await_go_ahead(
        &mut self,
        tag: &str,
        on_response: &mut OnResponse<'_>,
    ) -> Result<Option<Failure>, Failure> {
        loop {
            match self.step(tag, on_response).await? {
                Step::Continue(_) => return Ok(None),
                Step::Done(Err(refusal)) => return Ok(Some(refusal)),
                // Success, though the server never took the value: believed, a message it does
                // not have would count as saved.
                Step::Done(Ok(())) => return Ok(Some(Failure::Unreadable)),
                Step::Other => {}
            }
        }
    }

    /// Writes bytes that [`flush`](Self::flush) then sends on their way.
    pub async fn write(&mut self, bytes: &[u8]) -> Result<(), Failure> {
        let stream = self.stream()?;

        for chunk in bytes.chunks(WRITE_CHUNK) {
            match timeout(limits::SILENCE, stream.write_all(chunk)).await {
                Ok(Ok(())) => {}
                Ok(Err(_)) | Err(_) => return Err(Failure::Lost),
            }
        }

        Ok(())
    }

    pub async fn flush(&mut self) -> Result<(), Failure> {
        match timeout(limits::SILENCE, self.stream()?.flush()).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(_)) | Err(_) => Err(Failure::Lost),
        }
    }

    fn stream(&mut self) -> Result<&mut dyn Stream, Failure> {
        match &mut self.link {
            Link::Bare(transport) => Ok(transport.as_mut()),
            Link::Compressed(stream) => Ok(stream.as_mut()),
            Link::Gone => Err(Failure::Lost),
        }
    }

    /// Waits for the next response and takes note of it.
    pub async fn step(
        &mut self,
        tag: &str,
        on_response: &mut OnResponse<'_>,
    ) -> Result<Step, Failure> {
        let frame = self.next_frame().await?;

        self.accept(&frame, tag, on_response)
    }

    /// The next whole response, unless the server falls silent. A caller may stop waiting at any
    /// point: what has arrived stays and is part of what the next call returns.
    pub async fn next_frame(&mut self) -> Result<Vec<u8>, Failure> {
        loop {
            if let Some(frame) = self.frames.next_frame()? {
                return Ok(frame);
            }

            let stream: &mut dyn Stream = match &mut self.link {
                Link::Bare(transport) => transport.as_mut(),
                Link::Compressed(stream) => stream.as_mut(),
                Link::Gone => return Err(Failure::Lost),
            };

            match timeout(limits::SILENCE, stream.read(&mut self.chunk)).await {
                Ok(Ok(count)) if count > 0 => self.frames.feed(&self.chunk[..count]),
                Ok(_) | Err(_) => return Err(Failure::Lost),
            }
        }
    }

    /// Takes note of one response, for the command `tag`; an empty tag stands for none. An
    /// error means that the connection cannot go on.
    pub fn accept(
        &mut self,
        frame: &[u8],
        tag: &str,
        on_response: &mut OnResponse<'_>,
    ) -> Result<Step, Failure> {
        let Ok(response) = Response::read(frame) else {
            let is_answer = !tag.is_empty()
                && frame
                    .strip_prefix(tag.as_bytes())
                    .is_some_and(|rest| !rest.first().is_some_and(u8::is_ascii_alphanumeric));

            return if is_answer {
                Err(Failure::Unreadable)
            } else {
                tracing::debug!(bytes = frame.len(), "skipped a line that is no response");
                Ok(Step::Other)
            };
        };

        match &response {
            Response::Continue(text) => return Ok(Step::Continue(text.to_vec())),
            Response::Tagged { tag: ended, reply } => {
                if tag.is_empty() || !(ended.is_empty() || *ended == tag.as_bytes()) {
                    tracing::debug!("skipped the end of a command nobody sent");
                    return Ok(Step::Other);
                }

                return self.end(&response, reply, on_response).map(Step::Done);
            }
            Response::Status(reply) => {
                self.learn_capabilities(reply);

                if reply.status == Status::Bye && !self.is_leaving {
                    return Err(Failure::Lost);
                }
            }
            Response::Exists(count) => {
                if let Some(selected) = &mut self.selected {
                    selected.exists = *count;
                }
            }
            Response::Expunge => {
                if let Some(selected) = &mut self.selected {
                    selected.exists = selected.exists.saturating_sub(1);
                }
            }
            Response::Data { name, values } if name.eq_ignore_ascii_case(b"CAPABILITY") => {
                if let Ok(names) = tokens(values) {
                    self.set_capabilities(&names);
                }
            }
            Response::Fetch(_) | Response::Data { .. } => {}
        }

        on_response(&response)?;
        Ok(Step::Other)
    }

    fn end(
        &mut self,
        response: &Response<'_>,
        reply: &Reply<'_>,
        on_response: &mut OnResponse<'_>,
    ) -> Result<Result<(), Failure>, Failure> {
        let result = match reply.status {
            Status::Ok => {
                self.learn_capabilities(reply);
                on_response(response)
            }
            Status::No | Status::Bad => {
                let failure = Failure::from_reply(reply);
                tracing::debug!(status = ?reply.status, ?failure, "a command was refused");
                Err(failure)
            }
            Status::Bye => return Err(Failure::Lost),
            Status::PreAuth => return Err(Failure::Unreadable),
        };

        self.is_busy = false;
        Ok(result)
    }

    fn learn_capabilities(&mut self, reply: &Reply<'_>) {
        if let Some(code) = reply.code.filter(|code| code.is("CAPABILITY"))
            && let Ok(names) = code.tokens()
        {
            self.set_capabilities(&names);
        }
    }

    fn set_capabilities(&mut self, names: &[Token<'_>]) {
        self.capabilities = names
            .iter()
            .take(MAX_CAPABILITIES)
            .filter_map(|name| Some(name.text()?.to_uppercase()))
            .collect();
        self.knows_capabilities = true;
    }

    /// The server may have other capabilities after what comes next. Until it says so, the
    /// known ones hold.
    pub fn expect_capabilities(&mut self) {
        self.knows_capabilities = false;
    }

    /// Asks for the capabilities unless the server told them by itself.
    pub async fn ensure_capabilities(&mut self) -> Result<(), Failure> {
        if !self.knows_capabilities {
            self.run(Command::new("CAPABILITY")).await?;
        }

        Ok(())
    }

    /// Encrypts the connection. Everything the server said before is forgotten, since anyone on
    /// the way could have said it, and bytes that came with its go-ahead end the connection:
    /// an honest server is silent until the handshake (RFC 3501, section 6.2.1).
    pub async fn start_tls(&mut self) -> Result<(), Failure> {
        self.run(Command::new("STARTTLS")).await?;

        let was_silent = self.frames.take_rest().is_empty();
        let link = std::mem::replace(&mut self.link, Link::Gone);
        self.capabilities.clear();
        self.expect_capabilities();

        if let (Link::Bare(transport), true) = (link, was_silent)
            && let Some(encrypted) = transport.start_tls().await
        {
            self.link = Link::Bare(encrypted);
            return Ok(());
        }

        Err(Failure::Lost)
    }

    /// Compresses everything after this. A server that turns it down goes on uncompressed.
    pub async fn compress(&mut self) -> Result<(), Failure> {
        match self.run(Command::new("COMPRESS").word("DEFLATE")).await {
            Ok(()) => {}
            Err(Failure::Refused(_) | Failure::Throttled { .. }) => return Ok(()),
            Err(failure) => return Err(failure),
        }

        let received = self.frames.take_rest();

        self.link = match std::mem::replace(&mut self.link, Link::Gone) {
            Link::Bare(transport) => Link::Compressed(compressed(transport, received)),
            link => link,
        };
        Ok(())
    }

    /// Says goodbye, waiting a moment for the answer, and closes. A connection in the middle of
    /// something is only closed.
    pub async fn leave(mut self, patience: Duration) {
        if self.is_usable() {
            self.is_leaving = true;
            // The connection closes however this ends.
            let _ = timeout(patience, self.run(Command::new("LOGOUT"))).await;
        }
    }
}
