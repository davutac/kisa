//! Microsoft's token endpoint: a code or a refresh token in, an access token out.

use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use base64::alphabet::URL_SAFE;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use kisa_contracts::{EpochMs, ShellPort, redacted_debug, utf16_len};
use kisa_db::Clock;
use kisa_mail::Fut;
use kisa_net::{HttpError, HttpRequest, HttpsClient};
use kisa_text::whitespace::trim;
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use zeroize::Zeroizing;

use super::client_id::MicrosoftClientId;
use super::redirect::await_redirect;

const TOKEN_URL: &str = "https://login.microsoftonline.com/common/oauth2/v2.0/token";

/// What IMAP and SMTP need, and a refresh token. It is sent with every token request: left out, a
/// personal account's renewed token covers IMAP while SMTP refuses it (`535 5.7.3`).
const MAIL_SCOPE: &str = "https://outlook.office.com/IMAP.AccessAsUser.All https://outlook.office.com/SMTP.Send offline_access";

/// The browser sign-in also asks who signed in, so that a mailbox that will not open can be told
/// from another account picked on Microsoft's page.
pub(super) const SIGN_IN_SCOPE: &str = "https://outlook.office.com/IMAP.AccessAsUser.All https://outlook.office.com/SMTP.Send offline_access openid email";

const TOKEN_REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

/// A token counts as expired this long before Microsoft says it is.
const EXPIRY_MARGIN_MS: EpochMs = 60_000;
const DEFAULT_LIFETIME_SECONDS: f64 = 3600.0;
const MIN_LIFETIME_SECONDS: f64 = 60.0;
const MAX_LIFETIME_SECONDS: f64 = 86_400.0;
/// In UTF-16 units, exclusive.
const MAX_ADDRESS_LENGTH: usize = 320;

/// Why a sign-in or renewal did not produce tokens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum MicrosoftSignInError {
    #[error("the user declined on Microsoft's page")]
    Cancelled,
    #[error("the listener or the browser could not be started")]
    Local,
    /// Microsoft turned the request down. Only signing in again helps.
    #[error("Microsoft refused the request")]
    Refused,
    #[error("the browser sign-in was not finished in time")]
    Timeout,
    /// The service or the network failed. Nothing was refused, so the same request is worth
    /// trying again later.
    #[error("Microsoft's sign-in service is unavailable")]
    Unavailable,
}

pub(crate) struct MicrosoftTokens {
    pub(crate) access_token: SecretString,
    /// When the access token stops being used.
    pub(crate) expires_at: EpochMs,
    /// The token to renew with next. Microsoft issues a new one with each renewal and expects the
    /// old one to be discarded.
    pub(crate) refresh_token: Option<SecretString>,
    /// The address of whoever signed in, when the sign-in asked for it.
    pub(crate) signed_in_as: Option<String>,
}

redacted_debug!(MicrosoftTokens { expires_at });

/// Where tokens come from; replaced in tests.
pub(crate) trait TokenEndpoint: Send + Sync {
    /// Any status is an answer.
    fn post<'a>(
        &'a self,
        fields: &'a [(&'a str, &'a str)],
    ) -> Fut<'a, Result<TokenAnswer, HttpError>>;
}

pub(crate) struct TokenAnswer {
    pub(crate) status: u16,
    /// Holds tokens, so it is only ever decoded, and wiped.
    pub(crate) body: Zeroizing<Vec<u8>>,
}

pub(crate) struct HttpsTokenEndpoint {
    pub(crate) client: HttpsClient,
    pub(crate) url: String,
}

impl TokenEndpoint for HttpsTokenEndpoint {
    fn post<'a>(
        &'a self,
        fields: &'a [(&'a str, &'a str)],
    ) -> Fut<'a, Result<TokenAnswer, HttpError>> {
        Box::pin(async move {
            let request = HttpRequest::post_form(&self.url, fields)
                .header("accept", "application/json")
                .timeout(TOKEN_REQUEST_TIMEOUT);
            let response = self.client.send(&request).await?;

            Ok(TokenAnswer {
                status: response.status,
                body: response.body,
            })
        })
    }
}

/// Speaks Microsoft's protocol for one registered client. It keeps nothing.
pub struct MicrosoftOauth {
    client_id: MicrosoftClientId,
    endpoint: Arc<dyn TokenEndpoint>,
    clock: Clock,
}

impl MicrosoftOauth {
    pub fn new(client_id: MicrosoftClientId, client: HttpsClient, clock: Clock) -> Self {
        let endpoint = HttpsTokenEndpoint {
            client,
            url: TOKEN_URL.to_owned(),
        };

        Self::with_endpoint(client_id, Arc::new(endpoint), clock)
    }

    pub(crate) fn with_endpoint(
        client_id: MicrosoftClientId,
        endpoint: Arc<dyn TokenEndpoint>,
        clock: Clock,
    ) -> Self {
        Self {
            client_id,
            endpoint,
            clock,
        }
    }

    /// The whole browser sign-in: Microsoft's page, the redirect, and the code exchanged for
    /// tokens. Dropping the future stops it and closes its listener.
    pub(crate) async fn sign_in(
        &self,
        shell: &dyn ShellPort,
        login_hint: &str,
    ) -> Result<MicrosoftTokens, MicrosoftSignInError> {
        let redirect = await_redirect(self.client_id.as_str(), shell, login_hint).await?;

        self.request(&[
            ("code", redirect.code.expose_secret()),
            ("code_verifier", &redirect.verifier),
            ("grant_type", "authorization_code"),
            ("redirect_uri", &redirect.redirect_uri),
            ("scope", SIGN_IN_SCOPE),
            ("client_id", self.client_id.as_str()),
        ])
        .await
    }

    /// Renews an access token. The answer may carry the refresh token to use next.
    pub(crate) async fn renew(
        &self,
        refresh_token: &SecretString,
    ) -> Result<MicrosoftTokens, MicrosoftSignInError> {
        self.request(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token.expose_secret()),
            ("scope", MAIL_SCOPE),
            ("client_id", self.client_id.as_str()),
        ])
        .await
    }

    async fn request(
        &self,
        fields: &[(&str, &str)],
    ) -> Result<MicrosoftTokens, MicrosoftSignInError> {
        // Whatever kept the request from being answered, Microsoft refused nothing.
        let answer = self.endpoint.post(fields).await.map_err(|error| {
            tracing::warn!(%error, "Microsoft token request failed");
            MicrosoftSignInError::Unavailable
        })?;

        if (200..300).contains(&answer.status)
            && let Some(tokens) = read_tokens(&answer.body, (self.clock)())
        {
            return Ok(tokens);
        }

        // Read whatever the status: Microsoft describes a refusal in the body of a 400.
        let failure: Option<FailureJson> = serde_json::from_slice(&answer.body).ok();
        tracing::warn!(
            status = answer.status,
            "Microsoft token request failed: {}",
            failure
                .as_ref()
                .map_or("no error in the reply".to_owned(), |failure| {
                    describe_failure(
                        &failure.error,
                        failure.error_codes.as_deref().unwrap_or(&[]),
                    )
                })
        );

        let is_transient = answer.status >= 500
            || answer.status == 429
            || failure.as_ref().is_some_and(|failure| {
                matches!(
                    failure.error.as_str(),
                    "server_error" | "temporarily_unavailable"
                )
            });

        // A refusal needs Microsoft to have said so. Anything else unreadable is the service
        // misbehaving, which must not sign the account out.
        Err(if failure.is_some() && !is_transient {
            MicrosoftSignInError::Refused
        } else {
            MicrosoftSignInError::Unavailable
        })
    }
}

// Neither has a `Debug`, and no error about one is passed on: it would quote the reply.
#[derive(Deserialize)]
struct TokensJson {
    access_token: Zeroizing<String>,
    expires_in: Option<f64>,
    id_token: Option<String>,
    refresh_token: Option<Zeroizing<String>>,
}

#[derive(Deserialize)]
struct FailureJson {
    error: String,
    error_codes: Option<Vec<f64>>,
}

fn read_tokens(body: &[u8], now: EpochMs) -> Option<MicrosoftTokens> {
    let json: TokensJson = serde_json::from_slice(body).ok()?;
    let secret = |text: &Zeroizing<String>| {
        (!text.is_empty()).then(|| SecretString::from(text.as_str().to_owned()))
    };
    let lifetime = json
        .expires_in
        .unwrap_or(DEFAULT_LIFETIME_SECONDS)
        .clamp(MIN_LIFETIME_SECONDS, MAX_LIFETIME_SECONDS);

    Some(MicrosoftTokens {
        access_token: secret(&json.access_token)?,
        expires_at: now + (lifetime * 1000.0) as EpochMs - EXPIRY_MARGIN_MS,
        refresh_token: json.refresh_token.as_ref().and_then(secret),
        signed_in_as: json.id_token.as_deref().and_then(read_signed_in_address),
    })
}

/// The address in an ID token: a JWT whose middle part is base64url JSON. It came straight from
/// Microsoft over TLS and is only ever compared with the account's own address, so its signature
/// is not checked.
pub(crate) fn read_signed_in_address(id_token: &str) -> Option<String> {
    const ANY_PADDING: GeneralPurpose = GeneralPurpose::new(
        &URL_SAFE,
        GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
    );

    #[derive(Deserialize)]
    struct Claims {
        email: Option<String>,
        preferred_username: Option<String>,
    }

    let claims = ANY_PADDING.decode(id_token.split('.').nth(1)?).ok()?;
    let claims: Claims = serde_json::from_slice(&claims).ok()?;

    [claims.email, claims.preferred_username]
        .iter()
        .flatten()
        .map(|address| trim(address))
        .find(|address| address.contains('@') && utf16_len(address) < MAX_ADDRESS_LENGTH)
        .map(str::to_owned)
}

/// What may be logged of Microsoft's answer: its error name and Entra's numbered codes, which say
/// what to change in the registration. Never its description, which can quote the request.
pub(crate) fn describe_failure(error: &str, codes: &[f64]) -> String {
    let is_name = (1..=64).contains(&error.len())
        && error
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte == b'_');
    let mut description = if is_name { error } else { "unrecognized error" }.to_owned();

    for code in codes.iter().take(4) {
        description.push_str(&format!(" AADSTS{}", *code as i64));
    }

    description
}
