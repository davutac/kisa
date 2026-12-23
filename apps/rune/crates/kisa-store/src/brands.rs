//! Cached sender logos.
//!
//! They belong to a domain and not to an account: what a domain publishes is the same for all.

use kisa_contracts::{EpochMs, redacted_debug};
use kisa_db::{Db, Lane, StoreError};
use rusqlite::{OptionalExtension, params};

use crate::sql::execute;

const LOAD: &str = "Could not load sender brand";

const AVAILABLE_TTL_MS: EpochMs = 24 * 60 * 60 * 1000;
/// A domain without a logo is asked again sooner: it may have just published one.
const MISSING_TTL_MS: EpochMs = 60 * 60 * 1000;

/// What is known of a domain's logo.
#[derive(Clone, PartialEq, Eq)]
pub enum CachedBrand {
    /// The logo's SVG.
    Available(Vec<u8>),
    /// Looked for, and there is none to show.
    Missing,
}

/// A logo that was found.
#[derive(Clone, PartialEq, Eq)]
pub struct ResolvedBrand {
    pub authority_url: Option<String>,
    pub logo_data: Vec<u8>,
    pub logo_url: Option<String>,
}

redacted_debug!(ResolvedBrand {
    authority_url,
    logo_url
});

/// What is cached for a domain's selector and still fresh at `now`; `None` means look it up.
pub async fn read_cached_brand(
    db: &Db,
    domain: &str,
    selector: &str,
    now: EpochMs,
) -> Result<Option<CachedBrand>, StoreError> {
    let (domain, selector) = (domain.to_owned(), selector.to_owned());

    db.read(LOAD, move |connection| {
        connection
            .prepare_cached(
                "SELECT CASE WHEN status = 'available' THEN logo_data END
                 FROM mail_sender_brands
                 WHERE domain = ?1 AND selector = ?2 AND expires_at > ?3",
            )?
            .query_row(params![domain, selector, now], |row| {
                let logo: Option<Vec<u8>> = row.get(0)?;

                Ok(logo.map_or(CachedBrand::Missing, CachedBrand::Available))
            })
            .optional()
    })
    .await
}

/// Caches the outcome of a lookup, `None` when the domain has no logo.
pub async fn save_brand(
    db: &Db,
    domain: &str,
    selector: &str,
    resolved: Option<ResolvedBrand>,
) -> Result<(), StoreError> {
    let (domain, selector) = (domain.to_owned(), selector.to_owned());

    db.write(
        Lane::Background,
        "Could not cache sender brand",
        move |transaction, now| {
            let (status, ttl) = match resolved {
                Some(_) => ("available", AVAILABLE_TTL_MS),
                None => ("missing", MISSING_TTL_MS),
            };
            let (authority_url, logo_data, logo_url) = match resolved {
                Some(brand) => (brand.authority_url, Some(brand.logo_data), brand.logo_url),
                None => (None, None, None),
            };

            execute(
                transaction,
                "INSERT OR REPLACE INTO mail_sender_brands
                   (authority_url, domain, expires_at, logo_data, logo_url, selector, status,
                    updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    authority_url,
                    domain,
                    now + ttl,
                    logo_data,
                    logo_url,
                    selector,
                    status,
                    now
                ],
            )
            .map(drop)
        },
    )
    .await
}
