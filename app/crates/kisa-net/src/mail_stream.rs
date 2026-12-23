//! The connection an IMAP or SMTP client speaks over.

use std::fmt;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use kisa_contracts::{MailServer, ServerSecurity};
use rustls::pki_types::ServerName;
use socket2::{SockRef, TcpKeepalive};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpSocket, TcpStream, lookup_host};
use tokio::task::JoinSet;
use tokio::time::{sleep, timeout};
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;

use crate::error::ConnectError;
use crate::tls::Tls;

/// How long one address gets before the next is tried alongside it (RFC 8305).
const ATTEMPT_DELAY: Duration = Duration::from_millis(250);
const KEEPALIVE_AFTER: Duration = Duration::from_secs(30);

/// A connected mail server.
///
/// Neither buffers nor times anything after connecting: silence limits belong to the protocol,
/// which knows when it is waiting for an answer. A server that drops the connection without
/// closing TLS first shows up as an `UnexpectedEof` error, not as an end of input.
pub struct MailStream {
    connection: Connection,
    name: ServerName<'static>,
    tls: Tls,
}

enum Connection {
    Plain(TcpStream),
    Encrypted(Box<TlsStream<TcpStream>>),
}

impl MailStream {
    /// Connects to `server`. With [`ServerSecurity::Tls`] the stream is encrypted when this
    /// returns. With [`ServerSecurity::StartTls`] it is **not**: ask the server for STARTTLS and
    /// call [`start_tls`](Self::start_tls) before anything private is written.
    ///
    /// `within` covers all of it: the name lookup, every address tried, and the handshake.
    /// Dropping the future abandons the attempt.
    pub async fn connect(
        tls: &Tls,
        server: &MailServer,
        within: Duration,
    ) -> Result<Self, ConnectError> {
        let name =
            ServerName::try_from(server.host.clone()).map_err(|_| ConnectError::InvalidName)?;

        let connecting = async {
            let addresses = lookup_host((server.host.as_str(), server.port))
                .await
                .map_err(|_| ConnectError::Dns)?;
            let stream = Self {
                connection: Connection::Plain(connect_any(addresses.collect()).await?),
                name,
                tls: tls.clone(),
            };
            match server.security {
                ServerSecurity::Tls => stream.encrypt().await,
                ServerSecurity::StartTls => Ok(stream),
            }
        };
        timeout(within, connecting)
            .await
            .map_err(|_| ConnectError::TimedOut)?
    }

    /// Encrypts the connection once the server has agreed to STARTTLS.
    ///
    /// Call it right after the server's go-ahead, and throw away every byte received after that
    /// line and everything learned before it: until here anyone on the way could have added to
    /// what the server said (RFC 3207, section 6). A stream that is encrypted already is
    /// returned as it is.
    pub async fn start_tls(self, within: Duration) -> Result<Self, ConnectError> {
        timeout(within, self.encrypt())
            .await
            .map_err(|_| ConnectError::TimedOut)?
    }

    pub fn is_encrypted(&self) -> bool {
        matches!(self.connection, Connection::Encrypted(_))
    }

    async fn encrypt(self) -> Result<Self, ConnectError> {
        let Connection::Plain(tcp) = self.connection else {
            return Ok(self);
        };
        let encrypted = TlsConnector::from(self.tls.config().clone())
            .connect(self.name.clone(), tcp)
            .await
            .map_err(|error| ConnectError::from_handshake(&error))?;
        Ok(Self {
            connection: Connection::Encrypted(Box::new(encrypted)),
            name: self.name,
            tls: self.tls,
        })
    }
}

/// Connects to whichever address answers first, giving each a short head start over the next, so
/// a network with a broken IPv6 path costs a fraction of a second.
async fn connect_any(addresses: Vec<SocketAddr>) -> Result<TcpStream, ConnectError> {
    if addresses.is_empty() {
        return Err(ConnectError::Dns);
    }
    let mut waiting = alternate_families(addresses).into_iter();
    // Attempts still running are aborted when the set is dropped.
    let mut attempts = JoinSet::new();
    loop {
        if attempts.is_empty() {
            let Some(address) = waiting.next() else {
                return Err(ConnectError::Unreachable);
            };
            attempts.spawn(connect_one(address));
        }
        tokio::select! {
            biased;
            Some(finished) = attempts.join_next() => {
                if let Ok(Ok(stream)) = finished {
                    return Ok(stream);
                }
                if let Some(address) = waiting.next() {
                    attempts.spawn(connect_one(address));
                }
            }
            () = sleep(ATTEMPT_DELAY), if waiting.len() > 0 => {
                if let Some(address) = waiting.next() {
                    attempts.spawn(connect_one(address));
                }
            }
        }
    }
}

async fn connect_one(address: SocketAddr) -> io::Result<TcpStream> {
    let socket = match address {
        SocketAddr::V4(_) => TcpSocket::new_v4()?,
        SocketAddr::V6(_) => TcpSocket::new_v6()?,
    };
    // A mail connection can wait half an hour for news. The system's own default is to ask after
    // two hours whether the other side is still there.
    SockRef::from(&socket).set_tcp_keepalive(&TcpKeepalive::new().with_time(KEEPALIVE_AFTER))?;
    // Commands are written whole, so waiting to fill a segment only delays them.
    socket.set_nodelay(true)?;
    socket.connect(address).await
}

/// Keeps the system's order within a family and starts with the family it put first.
fn alternate_families(addresses: Vec<SocketAddr>) -> Vec<SocketAddr> {
    let starts_with_v6 = addresses.first().is_some_and(SocketAddr::is_ipv6);
    let (first, second): (Vec<_>, Vec<_>) = addresses
        .into_iter()
        .partition(|address| address.is_ipv6() == starts_with_v6);
    let mut second = second.into_iter();
    let mut ordered = Vec::new();
    for address in first {
        ordered.push(address);
        ordered.extend(second.next());
    }
    ordered.extend(second);
    ordered
}

impl fmt::Debug for MailStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MailStream")
            .field("encrypted", &self.is_encrypted())
            .finish_non_exhaustive()
    }
}

impl AsyncRead for MailStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        match &mut self.connection {
            Connection::Plain(tcp) => Pin::new(tcp).poll_read(context, buffer),
            Connection::Encrypted(tls) => Pin::new(tls).poll_read(context, buffer),
        }
    }
}

impl AsyncWrite for MailStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        match &mut self.connection {
            Connection::Plain(tcp) => Pin::new(tcp).poll_write(context, bytes),
            Connection::Encrypted(tls) => Pin::new(tls).poll_write(context, bytes),
        }
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        match &mut self.connection {
            Connection::Plain(tcp) => Pin::new(tcp).poll_flush(context),
            Connection::Encrypted(tls) => Pin::new(tls).poll_flush(context),
        }
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        match &mut self.connection {
            Connection::Plain(tcp) => Pin::new(tcp).poll_shutdown(context),
            Connection::Encrypted(tls) => Pin::new(tls).poll_shutdown(context),
        }
    }
}

#[cfg(test)]
mod tests;
