//! Lines out, replies in, and how long to wait for either.

use std::pin::pin;
use std::time::Duration;

use kisa_net::MailStream;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::time::{Instant, timeout, timeout_at};

use crate::failure::Failure;
use crate::message::WireMessage;
use crate::reply::{Reply, ReplyBuffer};

/// How long the other side may stay silent, or take nothing of what is being sent.
const SILENCE: Duration = Duration::from_secs(120);

/// How long one reply may take however steadily it trickles in.
const REPLY: Duration = Duration::from_secs(600);

/// How long to look for the reason after the server stopped taking the message.
const REASON: Duration = Duration::from_secs(5);

/// How long to spend on a polite goodbye.
const GOODBYE: Duration = Duration::from_secs(1);

pub(crate) struct Connection<S = MailStream> {
    stream: S,
    replies: ReplyBuffer,
}

impl Connection {
    pub(crate) fn is_encrypted(&self) -> bool {
        self.stream.is_encrypted()
    }

    /// The result starts with nothing received. Whatever arrived before the handshake is thrown
    /// away unread: it was not protected, so anyone could have added it (RFC 3207, section 6).
    pub(crate) async fn start_tls(self, deadline: Instant) -> Result<Self, Failure> {
        let within = deadline.saturating_duration_since(Instant::now());
        let stream = self
            .stream
            .start_tls(within)
            .await
            .map_err(|_| Failure::lost())?;
        Ok(Self::new(stream))
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> Connection<S> {
    pub(crate) fn new(stream: S) -> Self {
        Self {
            stream,
            replies: ReplyBuffer::default(),
        }
    }

    /// Sends whole lines. Fails if the server has said something nobody asked for: its next reply
    /// would be taken for the answer to the wrong command, and a stray "250" for "accepted".
    pub(crate) async fn send(&mut self, lines: &[u8]) -> Result<(), Failure> {
        self.expect_quiet()?;
        write(&mut self.stream, lines).await
    }

    pub(crate) fn expect_quiet(&mut self) -> Result<(), Failure> {
        let stray = self.replies.next().map_err(|_| Failure::lost())?;
        match stray {
            Some(reply) => Err(Failure::refused(reply.code())),
            None if self.replies.is_empty() => Ok(()),
            None => Err(Failure::lost()),
        }
    }

    pub(crate) async fn reply(&mut self) -> Result<Reply, Failure> {
        timeout(REPLY, async {
            loop {
                if let Some(reply) = self.replies.next().map_err(|_| Failure::lost())? {
                    return Ok(reply);
                }
                let mut chunk = [0; 4096];
                let read = timeout(SILENCE, self.stream.read(&mut chunk))
                    .await
                    .map_err(|_| Failure::lost())?;
                match read {
                    Ok(length) if length > 0 => self.replies.push(&chunk[..length]),
                    _ => return Err(Failure::refused(self.replies.unfinished_refusal())),
                }
            }
        })
        .await
        .map_err(|_| Failure::lost())?
    }

    pub(crate) async fn reply_by(&mut self, deadline: Instant) -> Result<Reply, Failure> {
        timeout_at(deadline, self.reply())
            .await
            .map_err(|_| Failure::lost())?
    }

    /// Sends the message and returns the server's verdict on it, which may also come early: a
    /// server that has seen enough refuses without waiting for the end.
    pub(crate) async fn send_message(&mut self, message: &[u8]) -> Result<Reply, Failure> {
        let written = {
            let (mut reader, mut writer) = tokio::io::split(&mut self.stream);
            let mut writing = pin!(async move {
                for piece in WireMessage::new(message) {
                    write(&mut writer, &piece).await?;
                }
                Ok(())
            });
            let mut chunk = [0; 4096];
            loop {
                tokio::select! {
                    // Writing goes first, so a reply is only seen here while the end of the
                    // message has not left yet.
                    biased;
                    written = &mut writing => break written,
                    read = reader.read(&mut chunk) => {
                        let length = match read {
                            Ok(length) if length > 0 => length,
                            _ => {
                                let code = self.replies.unfinished_refusal();
                                return Err(Failure::refused(code));
                            }
                        };
                        self.replies.push(&chunk[..length]);
                        if let Some(reply) = self.replies.next().map_err(|_| Failure::lost())? {
                            // Nothing but a refusal makes sense before the end. "Accepted" would
                            // be about something the server cannot have read.
                            return if reply.is_refusal() {
                                Ok(reply)
                            } else {
                                Err(Failure::lost())
                            };
                        }
                    }
                }
            }
        };
        match written {
            Ok(()) => self.reply().await,
            // The server stopped listening. If it said why, that is the verdict.
            Err(failure) => match timeout(REASON, self.reply()).await {
                Ok(Ok(reply)) if reply.is_refusal() => Ok(reply),
                Ok(Err(refused)) => Err(refused),
                _ => Err(failure),
            },
        }
    }

    /// Says goodbye without waiting for an answer. Nothing depends on it any more.
    pub(crate) async fn quit(mut self) {
        let _ = timeout(GOODBYE, async {
            self.stream.write_all(b"QUIT\r\n").await?;
            self.stream.shutdown().await
        })
        .await;
    }
}

async fn write(stream: &mut (impl AsyncWrite + Unpin), bytes: &[u8]) -> Result<(), Failure> {
    let writing = async {
        stream.write_all(bytes).await?;
        stream.flush().await
    };
    match timeout(SILENCE, writing).await {
        Ok(Ok(())) => Ok(()),
        _ => Err(Failure::lost()),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use tokio::io::duplex;
    use tokio::time::sleep;

    use super::*;

    /// All that is on its way at once. In memory, as a socket's buffers empty in real time and
    /// so out of step with a paused clock.
    const IN_FLIGHT: usize = 16 * 1024;

    fn large() -> Vec<u8> {
        format!("{}\r\n", "x".repeat(70)).repeat(2000).into_bytes()
    }

    #[tokio::test(start_paused = true)]
    async fn gives_up_when_the_server_stops_taking_the_message() {
        let (stream, _server) = duplex(IN_FLIGHT);
        let started = Instant::now();
        let ended = Connection::new(stream).send_message(&large()).await;
        assert_eq!(ended.err(), Some(Failure::lost()));
        let waited = started.elapsed();
        let expected = SILENCE + REASON;
        assert!(
            (expected..expected + Duration::from_secs(1)).contains(&waited),
            "{waited:?}"
        );
    }

    /// Cutting off a message that is still moving would leave its fate unknown.
    #[tokio::test(start_paused = true)]
    async fn keeps_sending_to_a_server_that_is_only_slow() {
        let (stream, mut server) = duplex(IN_FLIGHT);
        let slow = tokio::spawn(async move {
            let mut taken = Vec::new();
            while !taken.ends_with(b"\r\n.\r\n") {
                sleep(SILENCE / 2).await;
                let mut chunk = [0; IN_FLIGHT];
                let length = server.read(&mut chunk).await.unwrap();
                taken.extend_from_slice(&chunk[..length]);
            }
            server.write_all(b"250 2.0.0 OK\r\n").await.unwrap();
            taken.len()
        });
        let started = Instant::now();
        let reply = Connection::new(stream).send_message(&large()).await;
        assert_eq!(reply.unwrap().code(), Some(250));
        assert!(started.elapsed() > SILENCE * 2);
        assert_eq!(slow.await.unwrap(), large().len() + b".\r\n".len());
    }
}
