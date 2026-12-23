//! How values are stored in columns, and the few pieces of SQL several modules share.
//!
//! The TypeScript app opens the same file, so a value written here must be the text or number it
//! would have written: JSON as `JSON.stringify` gives it (no spaces, letters outside ASCII left as
//! they are), a boolean as 0 or 1, a 64-bit server counter as decimal text.

use kisa_db::StoreError;
use kisa_mail::MailError;
use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ToSql, ToSqlOutput, ValueRef};
use rusqlite::{Connection, Params, Row};
use serde::de::DeserializeOwned;
use serde::{Serialize, Serializer};

/// Ids named by one statement. Lists are bound as one JSON parameter and read with `json_each`, so
/// a statement's text is the same whatever the list's length and stays prepared.
pub const ID_CHUNK_SIZE: usize = 10_000;

/// Whether a message has a one-time code, as an SQL expression over a `mail_messages` row that is
/// not aliased: 1, 0, or NULL while its headers or body have not been checked.
///
/// It skips JSON parsing for ordinary mail, but only an exact field name can match, never a mention
/// in another value. Both ways of writing headers drop invalid OTP fields before storing them.
macro_rules! stored_code_state {
    () => {
        r#"CASE
  WHEN mail_messages.headers IS NULL THEN NULL
  WHEN mail_messages.headers LIKE '%otp-token%' AND EXISTS (
    SELECT 1 FROM json_each(mail_messages.headers) AS header
    WHERE lower(json_extract(header.value, '$.name')) = 'otp-token'
  ) THEN 1
  WHEN mail_messages.is_draft OR mail_messages.label_ids LIKE '%"SENT"%' THEN 0
  WHEN mail_messages.body_state = 'none' THEN NULL
  ELSE EXISTS (
    SELECT 1 FROM mail_body_codes
    WHERE mail_body_codes.account_id = mail_messages.account_id
      AND mail_body_codes.message_id = mail_messages.message_id
  )
END"#
    };
}

pub(crate) use stored_code_state;

/// JSON text, for a JSON column or for a list read with `json_each`.
pub fn to_json<T: Serialize + ?Sized>(value: &T) -> String {
    serde_json::to_string(value).expect("what is stored has text keys and cannot fail to serialize")
}

/// A JSON column. As part of a JSON row (see [`to_json`]) it is a string holding JSON, which is how
/// `->>` gives the column its text back unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Json<T>(pub T);

impl<T: Serialize> ToSql for Json<T> {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(to_json(&self.0).into())
    }
}

impl<T: DeserializeOwned> FromSql for Json<T> {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        serde_json::from_str(value.as_str()?)
            .map(Self)
            .map_err(FromSqlError::other)
    }
}

impl<T: Serialize> Serialize for Json<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&to_json(&self.0))
    }
}

/// An id column. The ids are another crate's types, so they cannot be read directly; to bind one,
/// use its `as_str`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Id<T>(pub T);

impl<T> FromSql for Id<T>
where
    T: TryFrom<String>,
    T::Error: std::error::Error + Send + Sync + 'static,
{
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        T::try_from(value.as_str()?.to_owned())
            .map(Self)
            .map_err(FromSqlError::other)
    }
}

/// A size or count. SQLite's integers are signed; a negative one reads as 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Count(pub u64);

impl FromSql for Count {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        i64::column_result(value).map(|count| Self(u64::try_from(count).unwrap_or_default()))
    }
}

/// A 64-bit server counter (UIDVALIDITY, a mod-sequence), kept as decimal text because JavaScript's
/// numbers cannot hold it. Text that is not one reads as `None`, as an absent one does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decimal(pub Option<u64>);

impl FromSql for Decimal {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        Ok(Self(value.as_str_or_null()?.and_then(|text| {
            // `parse` alone would also take a leading plus.
            text.bytes()
                .all(|byte| byte.is_ascii_digit())
                .then(|| text.parse().ok())?
        })))
    }
}

impl ToSql for Decimal {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(ToSqlOutput::Owned(
            self.0.map(|value| value.to_string()).into(),
        ))
    }
}

impl Serialize for Decimal {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.map(|value| value.to_string()).serialize(serializer)
    }
}

/// Inserts rows, or gives a row that is already there the new values of the `updated` columns.
///
/// The rows are one JSON parameter, an array of objects whose fields are named as the columns, so
/// one statement writes a batch of any size. `inserted_only` columns are set on new rows and left
/// alone on existing ones; a column in no list takes its default.
pub(crate) fn upsert(
    table: &str,
    key: &[&str],
    updated: &[&str],
    inserted_only: &[&str],
) -> String {
    let columns: Vec<&str> = [key, updated, inserted_only].concat();
    let values: Vec<String> = columns
        .iter()
        .map(|column| format!("inserted.value ->> '{column}'"))
        .collect();
    let updates: Vec<String> = updated
        .iter()
        .map(|column| format!("{column} = excluded.{column}"))
        .collect();

    // `WHERE true` keeps SQLite from reading the upsert's ON as a join's.
    format!(
        "INSERT INTO {table} ({}) SELECT {} FROM json_each(?1) AS inserted WHERE true
         ON CONFLICT ({}) DO UPDATE SET {}",
        columns.join(", "),
        values.join(", "),
        key.join(", "),
        updates.join(", ")
    )
}

/// Every row of a query, its statement kept prepared.
pub fn query_all<T>(
    connection: &Connection,
    sql: &str,
    params: impl Params,
    read: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
) -> rusqlite::Result<Vec<T>> {
    connection
        .prepare_cached(sql)?
        .query_map(params, read)?
        .collect()
}

/// Runs a statement that returns no rows, kept prepared. Gives the number of rows it changed.
pub fn execute(connection: &Connection, sql: &str, params: impl Params) -> rusqlite::Result<usize> {
    connection.prepare_cached(sql)?.execute(params)
}

/// A failed job as the mail engine's ports report it, with the same fixed sentence.
pub fn to_mail_error(error: StoreError) -> MailError {
    MailError::Store {
        message: error.what.to_owned(),
    }
}
