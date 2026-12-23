//! Encrypted SQLite: key file, open sequence, migrations, writer and reader threads.
//!
//! The file format, cipher settings and migration records are the TypeScript
//! app's, so either app can open what the other wrote. Nothing in this crate
//! knows about mail: `kisa-store` owns the SQL and runs it through [`Db`].

mod cipher;
mod db;
mod error;
mod job;
mod key;
mod migrate;
mod open;
mod paths;
mod queue;

pub use db::{Clock, Db, DbOptions, Lane, Mode, system_clock};
pub use error::{DatabaseError, DatabaseErrorReason, StoreError, StoreErrorReason};
pub use key::{
    DatabaseKey, InvalidDatabaseKey, KeyFileError, KeySealer, SealerError,
    load_or_create_database_key, seal_database_key,
};
pub use migrate::{MIGRATIONS, MigrateError, Migration, apply_migrations, apply_migrations_from};
pub use open::{OpenError, PageCache, open_encrypted};
pub use paths::{database_key_path, database_path};

/// The exact SQLite binding jobs are written against.
pub use rusqlite;
