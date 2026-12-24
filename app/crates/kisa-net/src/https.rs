//! Requests to services on the internet.

use std::error::Error;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::header::LOCATION;
use reqwest::{Client, ClientBuilder, Method, Url, redirect, retry};
use tokio::net::lookup_host;
use tokio::time::timeout;

use crate::address::is_public;
use crate::request::{HttpError, HttpRequest, HttpResponse, sort_error};
use crate::tls::Tls;

/// HTTPS only. Follows a redirect only when asked, keeps no cookies, never repeats a request on
/// its own, and does not use the system's proxy settings.
#[derive(Clone, Debug)]
pub struct HttpsClient {
    any_address: Client,
    public_addresses: Client,
}

impl HttpsClient {
    pub fn new(tls: &Tls) -> Result<Self, HttpError> {
        let build = |builder: ClientBuilder| {
            builder
                .https_only(true)
                .build()
                .map_err(|_| HttpError::NotAllowed)
        };
        Ok(Self {
            any_address: build(quiet_client(tls))?,
            public_addresses: build(quiet_client(tls).dns_resolver(Arc::new(PublicAddresses)))?,
        })
    }

    /// Any status is an answer, not an error. Dropping the future abandons the request.
    pub async fn send(&self, request: &HttpRequest) -> Result<HttpResponse, HttpError> {
        timeout(request.timeout, self.follow(request))
            .await
            .map_err(|_| HttpError::TimedOut)?
    }

    async fn follow(&self, request: &HttpRequest) -> Result<HttpResponse, HttpError> {
        let client = if request.public_addresses_only {
            &self.public_addresses
        } else {
            &self.any_address
        };
        let follows = request.redirects > 0 && request.method == Method::GET;
        let mut url = Url::parse(&request.url).map_err(|_| HttpError::NotAllowed)?;
        let mut followed = 0;
        loop {
            check_url(&url, request.public_addresses_only)?;
            let response = request
                .build(client, url.clone(), followed == 0)?
                .send()
                .await
                .map_err(|error| sort_error(&error))?;

            let location = response.headers().get(LOCATION);
            let Some(location) = location.filter(|_| follows && response.status().is_redirection())
            else {
                return HttpResponse::read(response, request.max_bytes).await;
            };
            if followed == request.redirects {
                return Err(HttpError::TooManyRedirects);
            }
            url = location
                .to_str()
                .ok()
                .and_then(|location| url.join(location).ok())
                .ok_or(HttpError::NotAllowed)?;
            followed += 1;
        }
    }
}

/// What both clients have in common: nothing remembered, nothing done unasked.
pub(crate) fn quiet_client(tls: &Tls) -> ClientBuilder {
    Client::builder()
        .tls_backend_preconfigured(tls.config().as_ref().clone())
        .no_proxy()
        .referer(false)
        .redirect(redirect::Policy::none())
        .retry(retry::never())
        // Requests are rare, and an idle connection links one to the next.
        .pool_max_idle_per_host(0)
}

fn check_url(url: &Url, public_addresses_only: bool) -> Result<(), HttpError> {
    let has_credentials = !url.username().is_empty() || url.password().is_some();
    if url.scheme() != "https" || has_credentials {
        return Err(HttpError::NotAllowed);
    }
    // An address written in the URL is never looked up, so the resolver would not see it.
    if public_addresses_only
        && let Some(address) = literal_address(url)
        && !is_public(address)
    {
        return Err(HttpError::NotAllowed);
    }
    Ok(())
}

/// The address, when the URL's host is one. The URL parser has already turned forms such as
/// `0x7f.1` into the plain one.
pub(crate) fn literal_address(url: &Url) -> Option<IpAddr> {
    let host = url.host_str()?;
    host.trim_start_matches('[')
        .trim_end_matches(']')
        .parse()
        .ok()
}

/// Looks a name up and refuses it if any of its addresses is not public. The connection goes to
/// what this returns, so there is no second lookup for a hostile name server to answer
/// differently.
struct PublicAddresses;

#[derive(Debug, thiserror::Error)]
#[error("the name leads to an address that is not public")]
pub(crate) struct AddressNotPublic;

impl AddressNotPublic {
    pub(crate) fn caused(error: &reqwest::Error) -> bool {
        let mut current: Option<&(dyn Error + 'static)> = Some(error);
        while let Some(error) = current {
            if error.is::<Self>() {
                return true;
            }
            current = error.source();
        }
        false
    }
}

impl Resolve for PublicAddresses {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let addresses: Vec<SocketAddr> = lookup_host((name.as_str(), 0)).await?.collect();
            if addresses.iter().any(|address| !is_public(address.ip())) {
                return Err(AddressNotPublic.into());
            }
            Ok(Box::new(addresses.into_iter()) as Addrs)
        })
    }
}

#[cfg(test)]
mod tests;
