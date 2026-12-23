//! Requests to a program on this computer.

use std::fmt;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};

use reqwest::{Client, Url};
use tokio::time::timeout;

use crate::https::{literal_address, quiet_client};
use crate::request::{HttpError, HttpRequest, HttpResponse, sort_error};
use crate::tls::Tls;

/// Plain HTTP to `127.0.0.0/8`, `::1` or `localhost`, and nowhere else: what is sent includes
/// the text of messages, and nothing on the way is encrypted. `localhost` is never looked up, and
/// redirects are never followed, so neither can lead off this computer.
#[derive(Clone, Debug)]
pub struct LoopbackClient {
    client: Client,
}

/// An answer that is read as it arrives, for a server that keeps sending events. Dropping it
/// closes the connection.
pub struct LoopbackStream {
    response: reqwest::Response,
}

impl LoopbackClient {
    pub fn new() -> Result<Self, HttpError> {
        let localhost = [
            SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
            SocketAddr::from((Ipv6Addr::LOCALHOST, 0)),
        ];
        let tls = Tls::trusting_nobody().map_err(|_| HttpError::NotAllowed)?;
        let client = quiet_client(&tls)
            .resolve_to_addrs("localhost", &localhost)
            .build()
            .map_err(|_| HttpError::NotAllowed)?;
        Ok(Self { client })
    }

    /// Any status is an answer, not an error. Dropping the future abandons the request.
    pub async fn send(&self, request: &HttpRequest) -> Result<HttpResponse, HttpError> {
        timeout(request.timeout, async {
            let stream = self.start(request).await?;
            HttpResponse::read(stream.response, request.max_bytes).await
        })
        .await
        .map_err(|_| HttpError::TimedOut)?
    }

    /// The request's timeout covers the wait for the status only, and its size limit does not
    /// apply: how long to listen and how much to keep is the caller's to decide.
    pub async fn open(&self, request: &HttpRequest) -> Result<LoopbackStream, HttpError> {
        timeout(request.timeout, self.start(request))
            .await
            .map_err(|_| HttpError::TimedOut)?
    }

    async fn start(&self, request: &HttpRequest) -> Result<LoopbackStream, HttpError> {
        let url = Url::parse(&request.url).map_err(|_| HttpError::NotAllowed)?;
        if !is_loopback(&url) {
            return Err(HttpError::NotAllowed);
        }
        let response = request
            .build(&self.client, url, true)?
            .send()
            .await
            .map_err(|error| sort_error(&error))?;
        Ok(LoopbackStream { response })
    }
}

impl LoopbackStream {
    pub fn status(&self) -> u16 {
        self.response.status().as_u16()
    }

    /// The next bytes, split wherever the network split them; `None` once the server is done.
    pub async fn next(&mut self) -> Result<Option<Vec<u8>>, HttpError> {
        let chunk = self.response.chunk().await.map_err(|e| sort_error(&e))?;
        Ok(chunk.map(|bytes| bytes.to_vec()))
    }
}

fn is_loopback(url: &Url) -> bool {
    let has_credentials = !url.username().is_empty() || url.password().is_some();
    url.scheme() == "http"
        && !has_credentials
        && match literal_address(url) {
            Some(address) => address.is_loopback(),
            None => url.host_str() == Some("localhost"),
        }
}

impl fmt::Debug for LoopbackStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LoopbackStream")
            .field("status", &self.status())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests;
