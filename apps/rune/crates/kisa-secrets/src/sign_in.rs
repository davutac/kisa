use kisa_contracts::{AccountId, SealContext, SealError, Sealer};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

const PASSWORD: &str = "password";
const MICROSOFT_OAUTH: &str = "microsoft-oauth";

/// What an account signs in with, as sealed in its `credentials` column. Its kind keeps one from
/// ever being read as the other, and any other sealed text from being sent to a server as either.
/// An access token is never stored: it is renewed from the refresh token and kept in memory only.
///
/// The JSON is the TypeScript app's, so that its rows can be converted one for one.
#[derive(Clone, Debug)]
pub enum SignIn {
    Password(SecretString),
    MicrosoftOauth { refresh_token: SecretString },
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Json<Text> {
    kind: Text,
    #[serde(skip_serializing_if = "Option::is_none")]
    password: Option<Text>,
    #[serde(skip_serializing_if = "Option::is_none")]
    refresh_token: Option<Text>,
}

impl SignIn {
    pub fn seal(&self, sealer: &dyn Sealer, account_id: &AccountId) -> Result<Vec<u8>, SealError> {
        let json = match self {
            Self::Password(password) => Json {
                kind: PASSWORD,
                password: Some(password.expose_secret()),
                refresh_token: None,
            },
            Self::MicrosoftOauth { refresh_token } => Json {
                kind: MICROSOFT_OAUTH,
                password: None,
                refresh_token: Some(refresh_token.expose_secret()),
            },
        };
        // Room for every character escaped, so that growing never leaves a copy behind.
        let secret = json.password.or(json.refresh_token).unwrap_or_default();
        let mut text = Zeroizing::new(Vec::with_capacity(secret.len() * 6 + 64));
        serde_json::to_writer(&mut *text, &json).map_err(|_| SealError::Unavailable)?;

        sealer.seal(SealContext::Account(account_id), &text)
    }

    /// Anything but a complete sign-in of a known kind is [`SealError::Unreadable`], and the error
    /// quotes nothing of it.
    pub fn open(
        sealer: &dyn Sealer,
        account_id: &AccountId,
        sealed: &[u8],
    ) -> Result<Self, SealError> {
        let text = sealer.open(SealContext::Account(account_id), sealed)?;
        let json: Json<String> =
            serde_json::from_slice(&text).map_err(|_| SealError::Unreadable)?;
        let password = json.password.map(SecretString::from);
        let refresh_token = json.refresh_token.map(SecretString::from);
        let given = |secret: Option<SecretString>| {
            secret
                .filter(|secret| !secret.expose_secret().is_empty())
                .ok_or(SealError::Unreadable)
        };

        match json.kind.as_str() {
            PASSWORD => Ok(Self::Password(given(password)?)),
            MICROSOFT_OAUTH => Ok(Self::MicrosoftOauth {
                refresh_token: given(refresh_token)?,
            }),
            _ => Err(SealError::Unreadable),
        }
    }
}
