//! DNS TXT records.

use std::time::Duration;

use hickory_resolver::TokioResolver;
use hickory_resolver::net::{DnsError as Refusal, NetError};
use hickory_resolver::proto::op::ResponseCode;
use hickory_resolver::proto::rr::{Name, RData};

/// For one name server, tried twice.
const ATTEMPT_TIMEOUT: Duration = Duration::from_secs(5);

/// Looks up TXT records with the name servers the system uses at that moment. They are read
/// afresh each time, since a laptop changes networks while Kisa runs, and nothing is cached here.
///
/// A lookup tells the domain's owner that somebody asked. For a sender's logo, that is allowed
/// only when remote images are.
#[derive(Clone, Debug)]
pub struct TxtResolver;

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DnsError {
    #[error("the name is not a valid one")]
    InvalidName,
    /// No answer, or a name server that failed. Trying again later may work.
    #[error("the name could not be looked up")]
    Unavailable,
}

impl TxtResolver {
    pub fn system() -> Self {
        Self
    }

    /// The TXT records of exactly `name`, each joined from its parts. Empty when the name does
    /// not exist or has none.
    pub async fn lookup(&self, name: &str) -> Result<Vec<String>, DnsError> {
        let mut name = Name::from_utf8(name).map_err(|_| DnsError::InvalidName)?;
        // Without it the system's search domains would be tried as well.
        name.set_fqdn(true);

        let resolver = Self::resolver().await.ok_or(DnsError::Unavailable)?;
        match resolver.txt_lookup(name).await {
            Ok(found) => Ok(found
                .answers()
                .iter()
                .filter_map(|record| match &record.data {
                    RData::TXT(txt) => {
                        Some(String::from_utf8_lossy(&txt.txt_data.concat()).into_owned())
                    }
                    _ => None,
                })
                .collect()),
            Err(NetError::Dns(Refusal::NoRecordsFound(none)))
                if matches!(
                    none.response_code,
                    ResponseCode::NoError | ResponseCode::NXDomain
                ) =>
            {
                Ok(Vec::new())
            }
            Err(_) => Err(DnsError::Unavailable),
        }
    }

    async fn resolver() -> Option<TokioResolver> {
        // Asks another process, or reads a file.
        let mut builder = tokio::task::spawn_blocking(TokioResolver::builder_tokio)
            .await
            .ok()?
            .ok()?;
        let options = builder.options_mut();
        options.timeout = ATTEMPT_TIMEOUT;
        options.attempts = 2;
        builder.build().ok()
    }
}
