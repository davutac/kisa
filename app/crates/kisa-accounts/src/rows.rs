//! The `mail_accounts` table. An account's `credentials` are read and written only here and only
//! sealed.

use kisa_contracts::{Account, AccountId, AccountProvider, EpochMs, MailServer, ServerSecurity};
use kisa_db::rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ValueRef};
use kisa_db::rusqlite::{self, Connection, OptionalExtension, Transaction, params};
use kisa_mail::store::{DialectKind, MailAccount};
use kisa_shared::mail_servers::shown_provider;
use kisa_store::sql::{Id, execute, query_all};

/// A column that holds the fixed name of an enum's value.
struct Named<T>(T);

macro_rules! named_columns {
    ($($name:ident),+) => {$(
        impl FromSql for Named<$name> {
            fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
                $name::parse(value.as_str()?)
                    .map(Self)
                    .ok_or(FromSqlError::InvalidType)
            }
        }
    )+};
}

named_columns!(AccountProvider, DialectKind, ServerSecurity);

/// In the user's order.
pub(crate) fn list(connection: &Connection) -> rusqlite::Result<Vec<Account>> {
    query_all(
        connection,
        "SELECT account_id, display_name, provider, imap_host FROM mail_accounts
         ORDER BY sort_order, created_at, account_id",
        [],
        |row| {
            let imap_host: String = row.get(3)?;

            Ok(Account {
                account_id: row.get::<_, Id<_>>(0)?.0,
                display_name: row.get(1)?,
                provider: shown_provider(row.get::<_, Named<_>>(2)?.0, &imap_host),
            })
        },
    )
}

pub(crate) fn find(
    connection: &Connection,
    account_id: &AccountId,
) -> rusqlite::Result<Option<MailAccount>> {
    connection
        .prepare_cached(
            "SELECT account_id, dialect, email, imap_host, imap_port, imap_security, provider,
               smtp_host, smtp_port, smtp_security, username
             FROM mail_accounts WHERE account_id = ?1",
        )?
        .query_row([account_id.as_str()], |row| {
            Ok(MailAccount {
                account_id: row.get::<_, Id<_>>(0)?.0,
                dialect: row.get::<_, Named<_>>(1)?.0,
                email: row.get(2)?,
                imap: MailServer {
                    host: row.get(3)?,
                    port: row.get(4)?,
                    security: row.get::<_, Named<_>>(5)?.0,
                },
                provider: row.get::<_, Named<_>>(6)?.0,
                smtp: MailServer {
                    host: row.get(7)?,
                    port: row.get(8)?,
                    security: row.get::<_, Named<_>>(9)?.0,
                },
                username: row.get(10)?,
            })
        })
        .optional()
}

/// The name the account signs in with, and its sealed sign-in.
pub(crate) fn sign_in(
    connection: &Connection,
    account_id: &AccountId,
) -> rusqlite::Result<Option<(String, Vec<u8>)>> {
    connection
        .prepare_cached("SELECT username, credentials FROM mail_accounts WHERE account_id = ?1")?
        .query_row([account_id.as_str()], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()
}

/// Adds an account after every other.
pub(crate) fn insert(
    transaction: &Transaction<'_>,
    account: &MailAccount,
    display_name: Option<&str>,
    credentials: &[u8],
    now: EpochMs,
) -> rusqlite::Result<()> {
    execute(
        transaction,
        "INSERT INTO mail_accounts (account_id, created_at, credentials, dialect, display_name,
           email, imap_host, imap_port, imap_security, provider, smtp_host, smtp_port,
           smtp_security, sort_order, updated_at, username)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13,
           (SELECT MAX(?2, COALESCE(MAX(sort_order) + 1, 0)) FROM mail_accounts), ?2, ?14)",
        params![
            account.account_id.as_str(),
            now,
            credentials,
            account.dialect.as_str(),
            display_name,
            account.email,
            account.imap.host,
            account.imap.port,
            account.imap.security.as_str(),
            account.provider.as_str(),
            account.smtp.host,
            account.smtp.port,
            account.smtp.security.as_str(),
            account.username,
        ],
    )
    .map(drop)
}

/// Gives a connected account another sign-in and changes nothing else about it.
pub(crate) fn replace_sign_in(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
    credentials: &[u8],
    now: EpochMs,
) -> rusqlite::Result<()> {
    execute(
        transaction,
        "UPDATE mail_accounts SET credentials = ?2, updated_at = ?3 WHERE account_id = ?1",
        params![account_id.as_str(), credentials, now],
    )
    .map(drop)
}

/// Replaces a sign-in only where `used` is still the one stored: an account removed meanwhile
/// must not come back, and one signed in again meanwhile must keep its newer sign-in.
pub(crate) fn rotate_sign_in(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
    used: &[u8],
    credentials: &[u8],
    now: EpochMs,
) -> rusqlite::Result<()> {
    execute(
        transaction,
        "UPDATE mail_accounts SET credentials = ?3, updated_at = ?4
         WHERE account_id = ?1 AND credentials = ?2",
        params![account_id.as_str(), used, credentials, now],
    )
    .map(drop)
}

/// False when the account is not connected.
pub(crate) fn rename(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
    display_name: Option<&str>,
    now: EpochMs,
) -> rusqlite::Result<bool> {
    execute(
        transaction,
        "UPDATE mail_accounts SET display_name = ?2, updated_at = ?3 WHERE account_id = ?1",
        params![account_id.as_str(), display_name, now],
    )
    .map(|count| count > 0)
}

pub(crate) fn set_position(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
    position: usize,
) -> rusqlite::Result<()> {
    execute(
        transaction,
        "UPDATE mail_accounts SET sort_order = ?2 WHERE account_id = ?1",
        params![account_id.as_str(), position as i64],
    )
    .map(drop)
}

pub(crate) fn delete(
    transaction: &Transaction<'_>,
    account_id: &AccountId,
) -> rusqlite::Result<()> {
    execute(
        transaction,
        "DELETE FROM mail_accounts WHERE account_id = ?1",
        [account_id.as_str()],
    )
    .map(drop)
}
