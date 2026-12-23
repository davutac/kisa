//! The connection below the protocol, so that a test can stand in for the network.

use async_compression::tokio::bufread::DeflateDecoder;
use async_compression::tokio::write::DeflateEncoder;
use kisa_mail::Fut;
use kisa_net::MailStream;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, BufReader};

use crate::limits;

/// A byte stream to a server.
pub(crate) trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}

impl<S: AsyncRead + AsyncWrite + Send + Unpin> Stream for S {}

/// A stream that is not wrapped in anything yet, so it can still be encrypted.
pub(crate) trait Transport: Stream {
    fn is_encrypted(&self) -> bool;

    /// Encrypts the stream after the server agreed to STARTTLS. `None` when that fails, for
    /// whatever reason: the stream is gone then.
    fn start_tls(self: Box<Self>) -> Fut<'static, Option<Box<dyn Transport>>>;
}

impl Transport for MailStream {
    fn is_encrypted(&self) -> bool {
        Self::is_encrypted(self)
    }

    fn start_tls(self: Box<Self>) -> Fut<'static, Option<Box<dyn Transport>>> {
        Box::pin(async move {
            match Self::start_tls(*self, limits::UPGRADE).await {
                Ok(stream) => Some(Box::new(stream) as Box<dyn Transport>),
                Err(error) => {
                    tracing::warn!(%error, "STARTTLS failed");
                    None
                }
            }
        })
    }
}

/// Undoes `COMPRESS=DEFLATE` (RFC 4978) on what is read and applies it to what is written.
/// `received` is what already arrived after the server's go-ahead: the first compressed bytes.
pub(crate) fn compressed(stream: Box<dyn Stream>, received: Vec<u8>) -> Box<dyn Stream> {
    let (reader, writer) = tokio::io::split(stream);
    let reader = std::io::Cursor::new(received).chain(reader);

    Box::new(tokio::io::join(
        DeflateDecoder::new(BufReader::new(reader)),
        DeflateEncoder::new(writer),
    ))
}
