//! What is asked of an HTTP server and what comes back, for both clients.

use std::fmt;
use std::time::Duration;

use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use reqwest::{Method, Url};
use serde::Serialize;
use serde::de::DeserializeOwned;
use zeroize::Zeroizing;

use crate::error::{ConnectError, tls_error_in};
use crate::https::AddressNotPublic;

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(15);
const DEFAULT_MAX_BYTES: usize = 1024 * 1024;

/// One request. Its `Debug` shows the method only: a URL, a header or a body can hold a token or
/// name a sender.
#[derive(Clone)]
pub struct HttpRequest {
    pub(crate) method: Method,
    pub(crate) url: String,
    headers: Vec<(&'static str, String)>,
    body: Option<Vec<u8>>,
    pub(crate) timeout: Duration,
    pub(crate) max_bytes: usize,
    pub(crate) redirects: u8,
    pub(crate) public_addresses_only: bool,
}

/// A kind of failure, without the URL or anything the server said.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum HttpError {
    /// Not a URL this client may ask, or a header that cannot be sent.
    #[error("the request is not one this client sends")]
    NotAllowed,
    #[error(transparent)]
    Connect(#[from] ConnectError),
    #[error("the request took too long")]
    TimedOut,
    #[error("the answer is larger than allowed")]
    TooLarge,
    #[error("the server redirected too many times")]
    TooManyRedirects,
    #[error("the connection broke before the answer was complete")]
    Interrupted,
}

/// A complete answer, whatever its status. The body is wiped when dropped, since a sign-in
/// service answers with tokens.
pub struct HttpResponse {
    pub status: u16,
    pub(crate) headers: HeaderMap,
    pub body: Zeroizing<Vec<u8>>,
}

impl HttpRequest {
    pub fn get(url: &str) -> Self {
        Self::new(Method::GET, url)
    }

    pub fn delete(url: &str) -> Self {
        Self::new(Method::DELETE, url)
    }

    /// `application/x-www-form-urlencoded`.
    pub fn post_form(url: &str, fields: &[(&str, &str)]) -> Self {
        let mut form = Url::parse("form:").expect("a fixed URL parses");
        form.query_pairs_mut().extend_pairs(fields);
        Self {
            body: Some(form.query().unwrap_or_default().as_bytes().to_vec()),
            ..Self::new(Method::POST, url)
        }
        .header("content-type", "application/x-www-form-urlencoded")
    }

    /// Fails only if `body` cannot be written as JSON.
    pub fn post_json(url: &str, body: &impl Serialize) -> Result<Self, HttpError> {
        let body = serde_json::to_vec(body).map_err(|_| HttpError::NotAllowed)?;
        Ok(Self {
            body: Some(body),
            ..Self::new(Method::POST, url)
        }
        .header("content-type", "application/json"))
    }

    fn new(method: Method, url: &str) -> Self {
        Self {
            method,
            url: url.to_owned(),
            headers: Vec::new(),
            body: None,
            timeout: DEFAULT_TIMEOUT,
            max_bytes: DEFAULT_MAX_BYTES,
            redirects: 0,
            public_addresses_only: false,
        }
    }

    /// Kisa adds no header of its own: no user agent, cookie or referrer.
    pub fn header(mut self, name: &'static str, value: &str) -> Self {
        self.headers.push((name, value.to_owned()));
        self
    }

    /// For the whole request, redirects and body included. 15 seconds unless set.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// The largest body accepted. 1 MiB unless set.
    pub fn max_bytes(mut self, max_bytes: usize) -> Self {
        self.max_bytes = max_bytes;
        self
    }

    /// Follows up to `count` redirects of a GET request. Without it a redirect is an answer like
    /// any other. Only [`HttpsClient`](crate::HttpsClient) follows any, and only to HTTPS.
    pub fn follow_redirects(mut self, count: u8) -> Self {
        self.redirects = count;
        self
    }

    /// Refuses every address that is not on the public internet, for a URL a stranger chose. The
    /// address that was checked is the one connected to, so a name cannot change its answer in
    /// between.
    pub fn public_addresses_only(mut self) -> Self {
        self.public_addresses_only = true;
        self
    }

    /// `with_credentials` is off after a redirect, which may lead to another server.
    pub(crate) fn build(
        &self,
        client: &reqwest::Client,
        url: Url,
        with_credentials: bool,
    ) -> Result<reqwest::RequestBuilder, HttpError> {
        let mut headers = HeaderMap::new();
        for (name, value) in &self.headers {
            let name = HeaderName::try_from(*name).map_err(|_| HttpError::NotAllowed)?;
            if name == reqwest::header::AUTHORIZATION && !with_credentials {
                continue;
            }
            let mut value = HeaderValue::try_from(value).map_err(|_| HttpError::NotAllowed)?;
            value.set_sensitive(true);
            headers.append(name, value);
        }
        let mut request = client.request(self.method.clone(), url).headers(headers);
        if let Some(body) = &self.body {
            request = request.body(body.clone());
        }
        Ok(request)
    }
}

impl HttpResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name)?.to_str().ok()
    }

    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// `None` when the body is not the JSON expected. Why is not told, since the reason would
    /// quote the body.
    pub fn json<T: DeserializeOwned>(&self) -> Option<T> {
        serde_json::from_slice(&self.body).ok()
    }

    /// Reads the whole body, giving up as soon as it is larger than allowed.
    pub(crate) async fn read(
        mut response: reqwest::Response,
        max_bytes: usize,
    ) -> Result<Self, HttpError> {
        if response
            .content_length()
            .is_some_and(|length| length > max_bytes as u64)
        {
            return Err(HttpError::TooLarge);
        }
        let mut body = Zeroizing::new(Vec::new());
        while let Some(chunk) = response.chunk().await.map_err(|e| sort_error(&e))? {
            if body.len() + chunk.len() > max_bytes {
                return Err(HttpError::TooLarge);
            }
            body.extend_from_slice(&chunk);
        }
        Ok(Self {
            status: response.status().as_u16(),
            headers: std::mem::take(response.headers_mut()),
            body,
        })
    }
}

/// Turns the HTTP library's error, which names the URL, into a kind.
pub(crate) fn sort_error(error: &reqwest::Error) -> HttpError {
    if let Some(tls) = tls_error_in(error) {
        return ConnectError::from_tls(tls).into();
    }
    if error.is_dns() {
        return if AddressNotPublic::caused(error) {
            HttpError::NotAllowed
        } else {
            ConnectError::Dns.into()
        };
    }
    if error.is_builder() {
        HttpError::NotAllowed
    } else if error.is_timeout() {
        HttpError::TimedOut
    } else if error.is_connect() {
        ConnectError::Unreachable.into()
    } else {
        HttpError::Interrupted
    }
}

impl fmt::Debug for HttpRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HttpRequest")
            .field("method", &self.method)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for HttpResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HttpResponse")
            .field("status", &self.status)
            .finish_non_exhaustive()
    }
}
