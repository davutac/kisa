# 08. Kisa mail engine and store: Rust port plan

Scope: `packages/mail`, `packages/database`, `apps/desktop/src/main/mail` (with `engine/`), `src/utility`, `src/main/database-process`, `src/main/demo`, and the database files in `src/main` that they need (`database*.ts`).

Path prefixes used in citations:

| Prefix  | Path                                 |
| ------- | ------------------------------------ |
| `P/`    | `packages/mail/src/`                 |
| `D/`    | `packages/database/`                 |
| `MM/`   | `apps/desktop/src/main/`             |
| `M/`    | `apps/desktop/src/main/mail/`        |
| `E/`    | `apps/desktop/src/main/mail/engine/` |
| `T/`    | `apps/desktop/tests/`                |
| `rune/` | the Rune checkout at rev `d6b9a626`  |

Labels on claims: **[ran]** means I executed it on 2026-12-22 (macOS arm64, cargo 1.100.0). **[read]** or no label means it comes from the source cited. **[unverified]** means nobody has checked it yet.

The current contract is `docs/architecture/mail-engine.md`. Read it before any work package below; this plan does not repeat its rationale.

## 1. Decisions

1. **The existing encrypted database opens unchanged [ran].** Link SQLite3 Multiple Ciphers (sqlite3mc) and pass the same four pragmas and the same 32 bytes. See section 3.
2. **The database key and saved sign-ins do not carry over by themselves.** Both are sealed by Electron `safeStorage`. Use Kisa's own recovery-key export and database import, then ask for each account's sign-in again. See section 3.4.
3. **Schema stays frozen during the port.** Reuse the 12 Drizzle SQL files byte for byte and write the same bookkeeping rows.
4. **One tokio runtime for the engine, one SQLite writer thread, one SQLite reader thread.** The Rune UI thread never awaits and never touches SQLite. See section 4.
5. **Write our own IMAP client over a small token parser.** No crate covers what Kisa uses, and the best parser silently loses Gmail labels in a case I reproduced. See section 5.1.
6. **Write our own SMTP client on tokio-rustls.** Kisa must know exactly when a message was handed over. See section 5.2.
7. **Port the hand-written MIME builder.** `E/outgoing-message.ts` builds messages itself; no MIME builder or message parser crate is needed.
8. **Demo mode is the first end-to-end fixture.** It runs the real engine against in-memory servers, so UI work can start before the network adapters exist.

## 2. Crate and module layout

A Cargo workspace at `native/`. It is outside the Bun workspaces (`apps/*`, `packages/*`), so it does not affect the Electron build. If the coordinator chose another root, only the prefix changes.

```text
native/
  Cargo.toml                      workspace, versions, [patch.crates-io]
  third_party/libsqlite3-sys/     0.40.0 with build.rs compiling sqlite3mc-src
  crates/
    kisa-text/      utf16, collate, html_text, entities, address, search_match, otp, body_code, preview
    kisa-mail/      ids, errors, session, smtp, store, dialects, headers, mime_structure,
                    text_decoding, attachments, listing, labels, sync, mutations, watch
    kisa-db/        open, key, migrate, worker, paths, recovery_key, import
    kisa-store/     sql, store, projections, message_content, reads, search, correspondents,
                    inline_images, trusted_senders, drafts, scheduled, brands
    kisa-imap/      wire (tokens), framing, commands, roles, special_use_names, session, connector
    kisa-smtp/      client, reply, transport
    kisa-engine/    runtime, supervisor, credentials, sessions, worker, engine, arrivals,
                    events, facade, inline_image_cache
    kisa-send/      outgoing_message, mail_send, held_sends, attachments/*, scheduled/*
    kisa-services/  brand (BIMI), notifications, badge, attachment_actions, download_mark
    kisa-demo/      accounts, mailbox, server, mime, attachments, transport, profile
```

Dependency direction: `kisa-text` <- `kisa-mail` <- {`kisa-store`, `kisa-imap`, `kisa-smtp`, `kisa-demo`} <- `kisa-engine` <- {`kisa-send`, `kisa-services`} <- the app crate. `kisa-db` depends on nothing of ours. No crate below the app depends on Rune, so all tests run headless.

Keep `kisa-mail` free of tokio-net, SQLite and Rune, as AGENTS.md requires of `packages/mail`.

## 3. Database compatibility

### 3.1 Answer

**Yes, the file `mail.sqlite` can be opened unchanged, given its 32-byte key.** No conversion, rekey or export is needed.

What I ran, on a scratch database with a dummy key (never the user's):

1. Node with Kisa's `better-sqlite3-multiple-ciphers` 13.2.0 created a database with the pragmas of `D/src/client.ts:46-51`, applied all 12 migrations with Drizzle, inserted rows, and exited without closing. That left a 45 KB uncheckpointed WAL.
2. Rust (`rusqlite` 0.43.0, patched `libsqlite3-sys` 0.40.0, `sqlite3mc-src` 208.0.0, which is sqlite3mc 2.8.0 on SQLite 3.54.1) opened it, recovered the WAL, saw 57 schema objects and 12 migration rows, matched an FTS5 prefix query, inserted a message, and passed `integrity_check`. It also exited without closing.
3. Node reopened it, found both messages through FTS, and `integrity_check` and `foreign_key_check` were clean.
4. A key with one bit changed fails with `SQLITE_NOTADB` (26) and changes nothing.

Not run: Windows and Linux builds, x86-64, the plaintext-to-encrypted `rekey` path, and a file of real size.

### 3.2 Why only sqlite3mc works

- Kisa's package bundles sqlite3mc 2.7.1 on SQLite 3.54.1. The cipher is sqlite3mc's ChaCha20-Poly1305, not SQLCipher's AES, so `rusqlite`'s `bundled-sqlcipher` feature cannot read it.
- `connection.key(buffer)` calls `sqlite3_key(db, bytes, 32)`. sqlite3mc treats those bytes as a **passphrase**: PBKDF2-HMAC-SHA256, 64007 iterations, with a 16-byte salt from the file header. The Rust code must therefore call `sqlite3_key` with the raw 32 bytes. Do not use sqlite3mc's `raw:` form and do not hex-encode.

### 3.3 Open sequence (order matters, `D/src/client.ts:46-77`, `:103-144`)

```rust
unsafe extern "C" {
    fn sqlite3_key(db: *mut ffi::sqlite3, key: *const c_void, len: c_int) -> c_int;
    fn sqlite3_rekey(db: *mut ffi::sqlite3, key: *const c_void, len: c_int) -> c_int;
}
```

1. Reject a key that is not 32 bytes: "Database encryption key must be 32 bytes".
2. If the file starts with `SQLite format 3\0` it is plaintext. Open it, `foreign_keys = ON`, `wal_checkpoint(TRUNCATE)`, `journal_mode = DELETE`, the cipher pragmas, `sqlite3_rekey`, close.
3. Open, then `cipher = 'chacha20'`, `legacy = 0`, `kdf_iter = 64007`, `plaintext_header_size = 0`.
4. `sqlite3_key`, then `SELECT count(*) FROM sqlite_master` to prove the key.
5. `foreign_keys = ON`, `journal_mode = WAL`, `synchronous = NORMAL`, `busy_timeout = 5000`, `cache_size = -131072` (KiB; decryption makes cache misses expensive, reason at `D/src/client.ts:53-60`).
6. Zero every copy of the key.

These pragmas return rows, so read them to the end; `execute` on a row-returning statement is an error in rusqlite.

**Linking.** `rusqlite` 0.43.0 needs `libsqlite3-sys` ^0.40.0, whose bundled bindings are for SQLite 3.54.1, the same version sqlite3mc 2.8.0 wraps. `rusqlite` 0.44.0 / `libsqlite3-sys` 0.41.0 bundle 3.55.0, which no released `sqlite3mc-src` wraps yet, so **pin 0.43.0**. The patch replaces the source path in `libsqlite3-sys/build.rs` (the `let (include_dir, source) = cfg_select!` block) with `sqlite3mc_src::source_dir()` and adds `sqlite3mc-src = "208.0.0"` to its build dependencies. Upgrade the three together.

Match the behaviour-affecting build options of `deps/defines.gypi` in Kisa's current package: `SQLITE_DQS=0`, `SQLITE_LIKE_DOESNT_MATCH_BLOBS`, `SQLITE_DEFAULT_WAL_SYNCHRONOUS=1`, `SQLITE_ENABLE_FTS5`, `SQLITE_ENABLE_STAT4`, `SQLITE_ENABLE_MATH_FUNCTIONS`, `SQLITE_ENABLE_UPDATE_DELETE_LIMIT`, `SQLITE_DEFAULT_FOREIGN_KEYS=1`. My build used these with `SQLITE_THREADSAFE=1`.

### 3.4 What does not carry over: the key and the sign-ins

| Item | Where | Sealed as |
| --- | --- | --- |
| Database key | `<db>.key` beside the file (`MM/database-path.ts`, `MM/database-key.ts:35-97`) | `safeStorage.encryptStringAsync(base64 of 32 bytes)` |
| Account sign-in | `mail_accounts.credentials` (`MM/auth/sealed-credentials.ts:13-60`) | the same, over JSON `{"kind":"password","password"}` or `{"kind":"microsoft-oauth","refreshToken"}` |

Reading these from Rust means re-implementing Chromium's OS encryption on three platforms. Public write-ups describe the macOS form as `v10` plus AES-128-CBC with a key derived from the "<App> Safe Storage" Keychain item, but I found nothing that confirms the output of Electron 45's _async_ API. **[unverified]**. The Keychain item also belongs to the Electron app, so another app reading it raises a system prompt.

**Plan (no reverse engineering):**

1. The Rust app has its own profile directory. It never opens the Electron profile's database in place. Two apps writing one live cache would run two sync engines and two schedulers.
2. First run offers "Bring your mail from Kisa". The user exports a recovery key in the Electron app, then picks the database and the `.kisa-key` file. Format: `{"format":"kisa-database-recovery-key","key":<base64>,"version":1}` (`MM/database-recovery-key.ts:9-61`).
3. The import code already does what is needed: copy with `-wal` and `-shm`, validate by migrating the copy, checkpoint, reseal the key, swap at next start with a backup (`MM/database-import.ts`, section 6.4).
4. `credentials` rows are then unreadable. Existing behaviour covers it: "Could not read the saved sign-in" makes the account ask to sign in again.
5. **Copy `attachments/drafts` too.** The import moves only the database, while drafts store absolute paths under `<userData>/attachments/drafts` (`M/draft-attachment-store.ts:26-29`). Without this step, scheduled mail with attachments goes to "attention: attachment-missing". During import, rewrite the stored paths and record each copy's new device, inode, times and size, because the identity check (6.7) compares them.
6. **Scheduled mail can be sent twice.** An imported copy contains the Electron app's pending `scheduled_messages`. On import, move every row that is not `sent` or `attention` to `attention` with `outcome-unknown`, so the user decides. Tell the user to stop using the old app.

An automatic macOS-only import (read the Keychain item after a system prompt) can be added later if a spike proves the format.

**New sealing.** Rune has `rune::credentials` (`Credentials::system()`, `write_account`, `read_account`, `delete_account`; `rune/crates/rune-shell/src/credentials.rs:143-271`), backed by Keychain, Credential Manager and Secret Service. Store one random 32-byte wrapping key there. Seal the database key file and each `credentials` blob with ChaCha20-Poly1305: prefix `KSR1`, 12-byte random nonce, ciphertext, with the account id (or `database-key`) as associated data. This keeps the one-row-per-account transaction behaviour. All calls are off the UI thread. `Credentials::memory()` exists for tests. On Linux, refuse to connect accounts when no Secret Service is available, as the `basic_text` refusal does today.

### 3.5 Migrations

Files: `D/drizzle/<name>/migration.sql`, 12 of them, `20261121231100_baseline` to `20261217202640_mail_body_codes`. Embed them with `include_str!` from their current location so neither app can drift.

The runner must reproduce Drizzle's records, or the other app would try to run a migration again:

- Order by folder name. `hash` = SHA-256 hex of the whole file text. `created_at` = UTC milliseconds of the first 14 name characters. Split on `--> statement-breakpoint`.
- Table: `__drizzle_migrations(id INTEGER PRIMARY KEY, hash text NOT NULL, created_at numeric, name text, applied_at TEXT)`. If only `(id, hash, created_at)` exists, add the two columns and fill `name` by matching milliseconds, then hash.
- Pending = local names not in the table. Run all pending statements and their inserts in **one** `BEGIN`/`COMMIT`; roll back everything on any error. `applied_at` is an ISO timestamp.
- Expected first and last rows from my run: 12 rows; the last is `20261217202640_mail_body_codes`, `created_at` 1797539200000, hash prefix `c11eb6f64b21`.

Never "clean up" these details:

- `mail_messages` columns are in a deliberate order with bodies last (`20261122234058_mail_messages_bodies_last`). A row walk to the subject must not cross the body.
- `mail_messages_fts` is external content over `mail_messages`, tokenizer `unicode61 remove_diacritics 2`, columns `subject, from_address, body_text`.
- The update trigger fires only for `UPDATE OF subject, from_address, body_text`. Label and flag writes must not name those columns in `SET`, or every read-state change re-tokenizes a body.
- FTS rows are keyed by `rowid`. Never use `INSERT OR REPLACE` on `mail_messages`: it changes the rowid and cascades `mail_body_codes`. Use `ON CONFLICT DO UPDATE`.
- `scheduled_messages` CHECK constraints encode the state machine. Keep relying on them.

### 3.6 Tables

| Table | Key | Notes |
| --- | --- | --- |
| `mail_accounts` | `account_id` (normalized address) | servers, dialect, provider, sealed `credentials`, `sort_order` |
| `mail_mailboxes` | account, path | `uid_validity`, `highest_modseq` as decimal text; `uid_next`, `skeleton_floor`, `flag_cursor`, `label_cursor` nullable, each null with a meaning (`D/src/schemas/mail-mailboxes.ts:12-49`) |
| `mail_message_locations` | account, mailbox, uid | one row per server copy; flags and labels as JSON text |
| `mail_messages` | account, message id | one logical message; `body_text` plain, `body_html` gzip, `body_state` none/ready/failed |
| `mail_body_codes` | account, message id | UTF-16 offset of a one-time code; FK cascade |
| `mail_threads` | account, thread id | list projection, rebuilt from messages |
| `mail_labels` | account, label id | catalog and colours |
| `mail_inline_images` | account, message, section | cached `cid:` images, `used_at` |
| `mail_drafts` | id | unique (account, thread) where thread is not null |
| `scheduled_messages` | draft id | FK cascade from drafts |
| `mail_sender_brands` | domain, selector | BIMI cache |
| `mail_trusted_image_senders` | account, sender |  |
| `signature_images`, `account_settings`, `ai_settings`, `composer_templates`, `test` |  | owned by other specs; created by the same migrations |

## 4. Threading, priority, cancellation

### 4.1 Threads

| Thread | Owns | Rule |
| --- | --- | --- |
| Rune UI thread | app state, views | Never blocks, never awaits |
| tokio runtime, 2 workers | sockets, timers, account loops | No SQLite, no long CPU work |
| tokio blocking pool | body preparation (HTML parse, gzip, code detection), file IO, SVG raster |  |
| `kisa-db-write` (std thread) | the only write connection, all transactions | One job at a time |
| `kisa-db-read` (std thread) | a `query_only` WAL connection | List pages, search, counts, conversation reads |

Today every database call goes through one semaphore and one utility process, first come first served (`MM/database-process/client.ts:36-56`), so a list read waits behind a body batch. The reader thread removes that wait. A read that starts after a write was acknowledged sees it, because each read opens a new WAL snapshot.

Memory: each connection has its own page cache. Start with 128 MiB for the reader, which serves search, and 32 MiB for the writer, then measure both. Each connection also pays the key derivation once at open.

Rune side: engine code never sees Rune types. The app crate implements `EngineEvents` with `AppHandle::update(&self, f: impl FnOnce(&mut S, &mut Tx) + Send + 'static)` (`rune/crates/rune-host/src/app/handle.rs:260`), which runs `f` on the UI thread in call order. Use `update_if` (`:272`) for progress. Rune's own `rune::task` pool stays for UI work; do not run the engine on it, because account loops live as long as the app.

### 4.2 Database worker

```rust
pub enum Lane { Foreground, Background }

impl Db {
    pub async fn write<T, F>(&self, lane: Lane, what: &'static str, job: F) -> Result<T, StoreError>
    where T: Send + 'static, F: FnOnce(&rusqlite::Transaction<'_>, i64 /* now ms */) -> rusqlite::Result<T> + Send + 'static;
    pub async fn read<T, F>(&self, what: &'static str, job: F) -> Result<T, StoreError>
    where T: Send + 'static, F: FnOnce(&rusqlite::Connection) -> rusqlite::Result<T> + Send + 'static;
}
```

- One job is one transaction (`BEGIN IMMEDIATE`). There is no way to hold a transaction across an `await`.
- `what` is the fixed message of today's typed error, such as "Could not load updated mail". `StoreError` carries that text, never SQL parameters.
- Foreground jobs run first. After 8 in a row, run one background job if any waits.
- A job whose caller has gone is skipped if it has not started, and completes if it has.
- Run each job in `catch_unwind`: in one process a panic must not take the store down. Roll back and return an error.
- `prepare_cached` with capacity 200, as `src/utility/database-process/database-executor.ts:34-64`.
- Body work is prepared before the transaction, on the blocking pool.

### 4.3 Locks and lanes that must survive the port

| Today | Rust | Contract |
| --- | --- | --- |
| Session lanes background, foreground, watch (`E/mail-sessions.ts:15-31`) | one `tokio::sync::Mutex<LanePool>` per (account, lane) | At most 3 IMAP connections per account; calls on a lane run one at a time |
| Cache lock (`E/mail-engine.ts:302-321`) | one `tokio::sync::Mutex<()>` per account | A background pass takes it **per mailbox**, so a user action waits for one mailbox at most (`E/mail-engine.ts:653-655`) |
| Account supervisor (`M/account-mail-work-supervisor.ts:24-129`) | `CancellationToken` + `TaskTracker` per account, plus a suspension count | Suspend cancels and _joins_ all work before anything is deleted; stays suspended until every suspension resumes |
| Scheduled per-draft lock (`M/scheduled-mail-keyed-serial.ts`) | keyed `tokio::sync::Mutex` with reference counts |  |

Lock order: foreground lane, then cache lock (`E/mail-engine.ts:1314-1322`). Background: background lane, then cache lock. Never take a lane while holding the cache lock.

### 4.4 Cancellation rules

- **Dropping a future in the middle of an IMAP command poisons the connection.** `Session` sets `in_flight = true` before writing and clears it at the tagged reply. The pool closes a session found in flight. This replaces "drop on interrupt or defect" (`E/mail-sessions.ts:115-132`).
- **Waiting on the server is stopped by asking, never by dropping.** `WatchOptions.stop` asks for `DONE` and waits for the tagged reply (`P/watch.ts:305-337`, `E/imap-session.ts:540-673`). If the server does not end the IDLE in 5 s, the connection is given up.
- **A send is not cancellable once started** (`E/smtp-transport.ts:169-173`). Run it in its own task that nobody aborts, and have disconnect and quit wait for it.
- Closing connections and clearing an account finish even when the caller is cancelled (`E/mail-engine.ts:1040`): spawn them, then await the handle.

### 4.5 Tests with time

Timers use `tokio::time`, wall-clock reads use an injected `Clock`. Tokio's paused clock advances when the runtime is idle, and it cannot see a job running on a `std::thread`. A test that pauses time must use an inline `Db` (jobs run on the calling task), or timers fire early.

## 5. Crates

Versions and dates read from the crates.io API on 2026-12-22. "Built" means they compiled together in one scratch crate with `rusqlite` 0.43.0 and the sqlite3mc patch. **[ran]** Rune pins toolchain 1.99.1 (`rune/rust-toolchain.toml`); every stated minimum below is at or under that.

| Need | Crate | Version (date) | Licence | Notes |
| --- | --- | --- | --- | --- |
| SQLite API | `rusqlite` | **0.43.0** (2026-11-15) | MIT | Built. Not 0.44.0, see 3.3 |
| sqlite3mc source | `sqlite3mc-src` | 208.0.0 (2026-12-14) | MIT AND CC0-1.0 AND Unlicense AND (CC0-1.0 OR Apache-2.0) | Built. First published 2026-09-23, one maintainer; ships checksummed upstream files, so vendoring is an easy fallback |
| Runtime | `tokio`, `tokio-util` | 1.55.0, 0.7.20 | MIT | Built |
| TLS | `rustls`, `tokio-rustls` | 0.23.49, 0.26.6 | Apache-2.0 OR ISC OR MIT; MIT OR Apache-2.0 | Built with `ring`, `tls12` |
| Trust roots | `rustls-platform-verifier` | 0.7.1 (2026-09-24) | MIT OR Apache-2.0 | Built. Uses the OS store |
| COMPRESS | `async-compression` | 0.4.54 (2026-11-24) | MIT OR Apache-2.0 | Built. Raw deflate |
| IMAP | own code |  |  | 5.1 |
| SMTP | own code |  |  | 5.2 |
| HTTPS (BIMI, Microsoft) | `reqwest` | 0.13.5 (2026-09-08) | MIT OR Apache-2.0 | Built, `rustls-no-provider`; install the `ring` provider at start |
| DNS (BIMI) | `hickory-resolver` | 0.26.4 (2026-11-24) | MIT OR Apache-2.0 | Built, `system-config` |
| Public suffixes | `psl` | 2.1.282 (2026-12-20) | MIT/Apache-2.0 | Built. The compiled-in list is Mozilla's; include its notice |
| Charsets | `encoding_rs` | 0.8.44 (2026-10-30) | (Apache-2.0 OR MIT) AND BSD-3-Clause | Built. Same WHATWG labels as `TextDecoder` |
| HTML parsing | `html5ever` | 0.40.1 (2026-09-14) | MIT OR Apache-2.0 | Built. Replaces parse5 for code detection |
| Regex | `regex`, `fancy-regex` | 1.13.2, 0.22.0 | MIT OR Apache-2.0; MIT | Built. `fancy-regex` only for lookbehind |
| Collation | `icu_collator` | 2.4.1 (2026-12-03) | Unicode-3.0 | Built. Replaces `localeCompare` |
| OTP-Token header | `sfv` | 0.17.0 (2026-12-11) | MIT OR Apache-2.0 | Built. RFC 8941 item |
| gzip | `flate2` | 1.1.11 (2026-11-06) | MIT OR Apache-2.0 | Built |
| SVG logo to PNG | `resvg` | 0.51.0 (2026-12-07) | Apache-2.0 OR MIT | Built. Replaces sharp |
| Sealing | `chacha20poly1305` | 0.11.0 (2026-08-05) | Apache-2.0 OR MIT | 0.10.1 is what I built |
| Secrets in memory | `secrecy`, `zeroize` | 0.10.3, 1.9.2 | Apache-2.0 OR MIT | Built |
| Dates | `jiff` | 1.1.1 (2026-12-09) | Unlicense OR MIT | Built |
| Other | `serde_json` 1.0.157, `sha2` 0.11.3, `base64` 0.23.1, `uuid` 1.29.3, `thiserror` 2.0.21, `tracing` 0.1.45, `unicode-normalization` 0.1.26, `unicode-properties` 0.1.5, `xattr` 1.7.0, `tempfile` 3.27.0 |  | MIT/Apache-2.0 (the two `unicode-*` also Unicode-3.0) | Built |
| Notifications, badge, clipboard | Rune: `rune-notify`, taskbar and clipboard APIs (`rune/ELECTRON.md:59-65`) |  |  | no extra crate |

### 5.1 IMAP: why our own client

What Kisa needs from the wire (`P/session.ts:122-221`, `E/imap-session.ts`): `ID`, `STARTTLS`, `LOGIN`, `XOAUTH2`, `ENABLE CONDSTORE`, `COMPRESS=DEFLATE`, `LITERAL+/-`, `LIST` with special-use, `STATUS`, `SELECT`, `UID FETCH` with `CHANGEDSINCE`, partial `BODY.PEEK[section]<0.n>`, `X-GM-MSGID/THRID/LABELS`, `UID STORE` of flags and `X-GM-LABELS`, `UID SEARCH` with `X-GM-RAW/MSGID/THRID`, `UID COPY`, `UID MOVE`, `UID EXPUNGE`, `APPEND`, `IDLE`, `LOGOUT`. Kisa does **not** use QRESYNC: imapflow sends it only when its option is set (`imap-flow.js:1396`), and Kisa does not set it. Leave it out.

| Crate | Version | Licence | Verdict |
| --- | --- | --- | --- |
| `io-imap` | 0.12.0 (2026-11-19) | MIT OR Apache-2.0 | Very active, six releases between 13 and 19 November, so the API moves. IDLE, MOVE, CONDSTORE. No Gmail extension in its feature list; built on `imap-codec` alpha |
| `imap-codec` | 2.0.0-alpha.10 (2026-11-02) | MIT OR Apache-2.0 | Good codec, still alpha after 2 years; no `X-GM-*` in its features |
| `imap-next` | 0.3.4 (2026-02-18) | MIT OR Apache-2.0 | On the same codec |
| `async-imap` | 0.12.0 (2026-09-30) | MIT OR Apache-2.0 | Closest: tokio, IDLE, COMPRESS, raw commands, Gmail ids and labels. A parse failure ends the stream, and its buffer limit is a fixed 512 MiB |
| `imap-proto` | 0.17.0 (2026-09-28) | MIT OR Apache-2.0 | The parser under `async-imap` |
| `imap` | 2.4.1 (2021) | Apache-2.0/MIT | Stale |

`imap-proto` 0.17.0 results, fed whole responses **[ran]**:

| Input | Result | Effect on Kisa |
| --- | --- | --- |
| `X-GM-LABELS ({3}\r\nb c)` | attribute becomes `Unknown` | **Labels silently vanish**; a sync would file the message as having none |
| `X-GM-LABELS ("\\Inbox")` | label text keeps both backslashes | Escapes are not removed from quoted strings; every string needs a second pass |
| malformed `BODYSTRUCTURE` | `Unknown` | No way to tell "absent" from "unreadable" |
| `STATUS (... SIZE 9)`, `SEARCH ... (MODSEQ 5)`, `ESEARCH`, `NAMESPACE`, `BINARY[]` | parse error | `async-imap` turns this into a dead connection |
| `[THROTTLED]`, `[NONEXISTENT]`, `[OVERQUOTA]` | text kept, code `None` | Fine; match on text as today |

**Design of `kisa-imap`** (about 1,500 lines, plus the name table):

- `framing`: read one full response, following literals. Limits from `E/imap-session.ts:45-55`: literal 64 MiB, response 96 MiB, connect 30 s, socket silence 2 min. Limits apply after inflation.
- `wire`: bytes to a token tree `enum Token { Atom(Vec<u8>), Quoted(Vec<u8>), Literal(Vec<u8>), Nil, List(Vec<Token>), Section(..) }`. Literals are allowed wherever a string is. Escapes are removed here, once.
- `commands`: typed writers and readers over tokens. An unknown attribute is skipped. A _requested_ attribute that cannot be read is a `Protocol` error for that message, never an empty value. An unreadable untagged line is logged without content and skipped; an unreadable tagged reply ends the connection.
- `session`: implements the port.

Differences from imapflow, chosen on purpose:

- Send `ENABLE CONDSTORE` only. imapflow also enables `UTF8=ACCEPT` and `IMAP4rev2` (`imap-flow.js:1396`), then carries workarounds for servers that get rev2 wrong. Without them, mailbox names are modified UTF-7 (write the 60-line codec; `utf7-imap` was last released in 2022), and `SEARCH` with non-ASCII text uses `CHARSET UTF-8` and literals. **[unverified]** against real servers with internationalized addresses.
- Keep `COMPRESS=DEFLATE`; it matters for the first sync. Flush after every command.

Behaviour to keep exactly:

- Error mapping order: authentication, throttle, mailbox missing, network or TLS, protocol, with fixed messages (`E/imap-session.ts:57-162`). Throttle pattern (`:75`): `\b(?:THROTTLED|too many simultaneous connections|bandwidth limit|OVERQUOTA|LIMIT)\b`, case-insensitive.
- Every UID command runs in a mailbox selected under the caller's `uid_validity`, reselects once on a mismatch, then fails `MailboxMissing` (`:721-744`).
- `move`: `UID MOVE`, or copy and expunge (`:854-873`). Expunge without UIDPLUS first unmarks other programs' `\Deleted` mail, and restores the marks after (`:460-500`).
- Roles (`:347-422`): with `SPECIAL-USE`, trust only attributes. Without it, an attribute beats a name.
- The folder-name table is `special-use.js` in imapflow 2.12.2 (`dist/esm/`, MIT). Port it as data with a licence note, including its folding and generic-token rules.
- An OAuth session is replaced 2 minutes before its token expires (`SESSION_EXPIRY_LEAD_MS`).
- `LOGOUT` waits at most 1 s (`:987`).

### 5.2 SMTP: why our own client

nodemailer calls the message stream only after the server accepts `DATA`. Kisa records that moment (`HandOverStream`, `E/smtp-transport.ts:33-49`): before it, a lost connection is a safe retry; after it, the outcome is unknown and must never be retried.

- `lettre` 0.11.26 (2026-12-09, MIT): `send` is one call. Its low-level connection is public, but it does not report which step failed.
- `mail-send` 0.7.0 (2026-11-01, Apache-2.0 OR MIT): the steps are public (`mail_from`, `rcpt_to`, `cmd`, `write_message`), so it could be made to work. Its transparency writer issues one small write per dotted line and its reader drops bytes after a reply.

The client is about 400 lines: `EHLO [127.0.0.1]`, `STARTTLS`, `AUTH PLAIN/LOGIN/XOAUTH2`, `MAIL FROM`, `RCPT TO`, `DATA`, `QUIT`. Set `handed_over = true` when `354` arrives, before the first body byte.

Error mapping (`E/smtp-transport.ts:72-120`): authentication codes to `Auth`; reply >= 500 to `Rejected`; >= 400 to `Throttled`; otherwise `handed_over` to `Unknown`; envelope or message errors to `Protocol`; else `Connection`. Connect and greeting 30 s, socket 120 s, STARTTLS required when configured (`:148-162`). A partly refused recipient list succeeds with `refused` filled.

### 5.3 TLS and DNS differences to know

- Node trusts its bundled Mozilla roots; the platform verifier trusts the OS store. That adds company roots and follows OS removals. Accept it.
- rustls has no static-RSA key exchange and no TLS 1.0/1.1. Kisa already needs TLS 1.2, but an old TLS 1.2 server that offers only RSA key exchange would stop connecting. Report it as a connection failure with a clear message.

## 6. Module contracts

Rust names follow the TypeScript ones in snake case. Only what is easy to get wrong is listed; the cited file is the reference.

### 6.1 `kisa-mail` (from `packages/mail`)

```rust
pub enum MailError {
    Auth { account_id: AccountId, message: String },
    Connection { account_id: AccountId, message: String },
    Throttled { account_id: AccountId, message: String, retry_after: Option<Duration> },
    Protocol { account_id: AccountId, message: String },
    MailboxMissing { account_id: AccountId, path: String },
    Hidden { account_id: AccountId, message: String },
    SendRejected { account_id: AccountId, message: String },
    SendUnknown { account_id: AccountId, message: String },
    Store { message: String },
}
```

Mirror `P/errors.ts:7-101`. Transport errors are the first five; only `Connection` and `Throttled` are retryable (`:93-100`). `cause` values go to redacted logs, not into the type.

Demo mode picks its adapters at run time, so the ports are object-safe:

```rust
pub type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
pub trait ImapConnector: Send + Sync {
    fn connect(&self, request: ImapConnectRequest) -> Fut<'_, Result<Box<dyn ImapSession>, MailError>>;
}
pub trait SmtpTransport: Send + Sync {
    fn send(&self, request: SmtpSendRequest) -> Fut<'_, Result<SmtpSendResult, MailError>>;
}
```

`ImapSession` has the methods of `P/session.ts:122-221`, taking `&mut self`, plus `close(self: Box<Self>)`. The store port has the 24 methods of `P/store.ts:204-362`.

| Module | Contract |
| --- | --- |
| `ids` (`P/ids.ts`) | System labels `INBOX SENT DRAFT SPAM TRASH STARRED IMPORTANT UNREAD`; user labels are `u:` + path. `INBOX` by name in any case is the inbox role |
| `dialects` (`P/dialects.ts`) | Gmail ids are decimal text, up to 20 digits. **Generic ids must hash identically or every cached message is duplicated**: `h:` + first 32 hex characters of SHA-256 over `kind + "\0" + value` (`:207-208`). `kind` is `id` for a Message-ID, else `fallback` over date ms, lower-case sender, subject and size, joined by `\0` (`:218-236`). Pin with golden values from the TypeScript code |
| `headers` (`P/headers.ts`) | At most 1000 headers; RFC 2047 decoding; a flag for truncated input, which code detection must respect |
| `mime_structure` (`P/mime-structure.ts:61-67`) | Depth 16, 500 parts, filename 255 UTF-16 units, text part 5 MiB, text total 8 MiB; prefer the HTML alternative; a single-part message is section `1` |
| `text_decoding` (`P/text-decoding.ts:25-124`) | `us-ascii` means strict UTF-8, else windows-1252. Unknown charset means UTF-8. Lenient base64 and quoted-printable, so write these by hand; the `base64` crate is too strict |
| `listing` (`P/listing.ts:30-89`) | Which copies label a message, which messages a row lists, which places a conversation is in |
| `labels` (`P/labels.ts`) | Reserved names, 200 characters, create, rename, delete. Deleting a folder moves its mail to Archive first |
| `sync` (`P/sync.ts`) | 6.2 |
| `mutations` (`P/mutations.ts`) | 6.3 |
| `watch` (`P/watch.ts`) | Outcomes ahead, arrived, quiet, unavailable. Compare before waiting. The second mailbox is asked to stop, never raced |

### 6.2 Sync

Constants (`P/sync.ts:45-61`): skeleton batch 500, body batch 25, flag head 500, flag slice 2000.

1. Order of mailboxes: all and inbox, sent, drafts, archive and none, flagged and important, junk, trash; ties by locale-aware path order (`:190-209`).
2. `sync_account` (`:1081-1134`): discover mailboxes, then per mailbox under the cache lock: `STATUS`, new mail above `uid_next`, flags, deletions, drift check.
3. A mailbox that will not open is left out of the pass, except the Inbox and Gmail's All Mail, which fail it (`:1045-1056`).
4. Whatever earlier mailboxes saved is still handed over when a later one fails (`salvage`, `:178`). Not when the pass is cancelled.
5. A UIDVALIDITY change resets the mailbox's copies and keeps messages and bodies.
6. With CONDSTORE, `CHANGEDSINCE` the stored value. Without it, reread the newest 500 and one 2000-slice per pass; `flag_cursor` makes that resumable (`:625-713`).
7. Drift (`:748-858`): compare counts only when the mailbox is fully cached and the server state did not move during the pass. Stop comparing a count that a repair could not reconcile.
8. Skeleton walk (`:1138-1183`): newest first by UID window of 2000, widened by 4 over sparse ranges. `skeleton_floor` is saved **in the same transaction** as the batch.
9. Bodies (`:1286-1430`): recheck the copy's identity before storing, so a body is never saved from another message's UID. A body the server cannot return becomes `failed`; a failed connection leaves it `none`.
10. "Arrived" means a message id not known before, found after the walk. Moves and walk results are never announced (`E/mail-store.ts:755-762`).

### 6.3 Mutations

- A change goes to the server first, then reads the changed copies back with one fetch and caches what the server says, not what was asked (`P/mutations.ts:233`).
- Before a move to Trash or Spam, remember where each copy was, in memory only, up to 10,000 messages (`E/mail-store.ts:1158-1205`). Undo uses it. After a restart, restore goes to the Inbox.
- Report spam never moves the user's own sent copies. Delete forever acts only on mail in Trash or Spam.
- Copy the user-visible error strings exactly from `P/mutations.ts` and `P/labels.ts`.
- A failed action always requests a sync (`E/mail-engine.ts:1352`), because the server may have applied part of it.

### 6.4 `kisa-db`

| Module | Contract |
| --- | --- |
| `key` (`MM/database-key.ts`) | Missing key file: create one. **An unreadable key file is an error and is never replaced.** Written to a temporary file with mode 0600, synced, renamed |
| `paths` (`MM/database-path.ts`) | `database/mail.sqlite`, `mail.dev.sqlite` in development, key beside it |
| `runtime` (`D/src/runtime.ts:13-184`) | Reasons create-directory, open, migrate, query, not-ready. Close the connection when a later step fails |
| `import` (`MM/database-import.ts`) | Manifest `<db>.pending-import.json` with `step` pending, swapping, restoring. Replaced by rename, never deleted first. Backup in `backups/before-import-<uuid>`. A crash at any step resumes or restores. Port its 31 tests before changing anything in it. Refused in demo mode |

`src/utility/database-process/*`, `MM/database-process/*` and `D/src/remote-client.ts` disappear. What they guaranteed, one logical operation at a time, is now the writer thread.

### 6.5 `kisa-store`: SQL that matters

**Binding.** Lists are bound as one JSON parameter and read with `json_each(?)`, in chunks of 10,000 ids, so statement text is stable and the cache works (`E/mail-database.ts:54-230`). Keep this instead of rusqlite's `rarray`: the plan tests assume it. JSON text written by Rust must match `JSON.stringify` in shape: no spaces, non-ASCII left as is.

**Projections.** One write is one transaction: change copies, `recompute_messages`, then `recompute_threads`, then save progress.

- `recompute_messages` (`E/mail-store.ts:131-223`): a message's labels are the union that `labels_of_copies` allows. Write only messages whose labels changed.
- `recompute_threads` (`:231-393`): read messages ordered by `received_at, message_id`. The subject is the first message's; sender and time are the last one's; the snippet is the newest non-empty one. `spam_added_at` is kept from the old row. The one-time code comes from the newest message whose code state is not "none", and only if that state is "has a code"; an unchecked newer message therefore hides an older code. Delete rows for threads without messages.
- Label order: `INBOX, UNREAD, STARRED, IMPORTANT, SENT, DRAFT, SPAM, TRASH`, then user labels by locale order (`:87-112`). The comparison `same_labels` is order-sensitive. **If Rust sorts user labels differently from ICU, the first pass rewrites every such row once.** Use `icu_collator` with the root locale. The locale Electron uses today is the user's, so a one-time rewrite is possible and harmless.

**Metadata upsert** (`:621-637`) sets only its 15 metadata columns. It never touches bodies, labels or headers of an existing row.

**Orphans.** `collect_orphans` does nothing while any synced mailbox has `skeleton_floor IS NULL OR skeleton_floor > 1` (`:1321-1350`). A message without copies may only be waiting for the walk.

```sql
NOT EXISTS (SELECT 1 FROM mail_message_locations
            WHERE account_id = mail_messages.account_id AND message_id = mail_messages.message_id)
```

**Statements whose plan is forced.** Keep the exact form:

| Query | Form | Source |
| --- | --- | --- |
| Unread Inbox count, badge | `FROM mail_threads INDEXED BY mail_threads_unread_idx`, conditions as literals `= 1`, `= 0`. A bound parameter cannot use the partial index | `E/mail-reads.ts:582-683` |
| Relist hidden | `mail_threads INDEXED BY mail_threads_trash_idx` (or `_spam_idx`) `CROSS JOIN mail_messages` | `E/mail-store.ts:1368-1443` |
| Body candidates by id | `+body_state = 'none'`, the unary plus stops the queue index | `:1275-1290`, `:2014` |
| Search | `WITH matched AS MATERIALIZED (...)` then `FROM matched CROSS JOIN mail_threads t ON ...` | `M/mail-search.ts:213-345` |
| Prefix tests | `substr(value, 1, length(prefix)) = prefix`, not `LIKE` | `E/mail-store.ts:549-561` |

**List page** (`E/mail-reads.ts:145-257`): 50 rows, fetch 51, order `latest_at DESC, account_id ASC, thread_id ASC`, keyset cursor on the same three. Labels compare with `lower()`, which folds ASCII only; the catalog folds beyond ASCII in code. Keep both.

**Search** (`M/mail-search.ts`): default 50 results, maximum 200; at most 5000 matched messages, best-scored for text and newest for filters only. Score `bm25(mail_messages_fts, 10, 6, 1)`, grouped per thread by `min(score)`. Order:

```sql
matched.score + 4 * (1.0 - 1.0 / (1.0 + max(0, :now - t.latest_at) * 1.0 / 7776000000)) ASC,
t.latest_at DESC, t.account_id ASC, t.thread_id ASC
```

Spam is left out unless a `label:spam` filter is present. Query text becomes quoted prefix phrases (`M/search-match.ts`).

**Correspondents** (`M/correspondent-cache.ts`): in memory, 10,000 per account, built from received and sent mail outside Spam, updated only after a commit succeeds.

**Drafts** (`M/mail-drafts.ts`): saving a conversation draft deletes the existing one for that (account, thread) and inserts, in one transaction. A held or scheduled draft refuses ordinary saves. Attachment files that are no longer referenced are deleted after commit.

**Scheduled** (`M/scheduled-mail-database.ts`): every transition is an `UPDATE ... WHERE` guarded by status, attempt id or revision, and account existence. Zero rows changed means someone else won. Due order: `next_attempt_at, scheduled_at, draft_id`, 25 per page; skip suspended accounts and continue.

### 6.6 `kisa-engine`

Timings (`E/mail-engine.ts:222-261`): poll 2 min; one wait 5 min; new-mail cycles at least 5 s apart; other refreshes 2 s, second mailbox 10 s; cycle budget 20 s; recent bodies 365 days; retries 5 s, 15 s, 60 s, 5 min; at most 200 upserts per event; progress at most once a second; sync on focus at most every 30 s (`:941`). Idle connections close after 2 min (`E/mail-sessions.ts:22`).

| Module | Contract |
| --- | --- |
| Cycle (`E/mail-engine.ts:622-718`) | Sync pass, publish, announce arrivals, then until the budget ends: relabel step, skeleton step, recent bodies, and older bodies only when nothing else is left |
| Worker (`E/account-worker.ts`) | One loop per account. Its phase is the only source for sync status and index progress. A wake during a cycle causes one more cycle. A refused sign-in stops the loop until the user signs in |
| Events (`:342-389`) | Threads the user acted on come first, then newest, cut at 200. Never a full reload event: it would jump the list |
| Sessions (`E/mail-sessions.ts:99-132`) | A refused OAuth token is renewed once; a refused fresh token or password is final. Drop the session on Auth, Connection, Throttled |
| Credentials (`E/account-credentials.ts:21-103`, `MM/auth/microsoft-access-tokens.ts:27-133`) | One renewal at a time per account; at least 5 minutes left. A rotated refresh token is stored by `UPDATE` only, so a removed account does not come back |
| Open thread (`E/mail-engine.ts:1465-1535`) | Show the cache at once; fetch missing bodies and `cid:` images (3 at a time) and mark read afterwards |
| Forget account (`:1025-1055`) | Suspend, join, close connections, clear the store, refresh the badge. Full disconnect order: `MM/auth/disconnect-account.ts:50-98` |

Facade for the UI, one method per current engine export (`E/mail-ipc.ts`, `E/mail-engine.ts`):

```rust
#[derive(Clone)] pub struct Engine(Arc<Inner>);
impl Engine {
    pub fn spawn<T: Send + 'static>(&self, work: impl Future<Output = T> + Send + 'static) -> JoinHandle<T>;
    pub async fn thread_page(&self, request: ThreadPageRequest) -> Result<ThreadPage, MailError>;
    pub async fn load_thread(&self, account: AccountId, thread: ThreadId) -> Result<ThreadView, MailError>;
    pub async fn apply(&self, account: AccountId, threads: Vec<ThreadId>, action: ThreadAction) -> Result<(), MailError>;
    // ... search, counts, labels, attachments, drafts, send, scheduled
}
pub trait EngineEvents: Send + Sync {
    fn threads_changed(&self, changes: Vec<ThreadListChange>);
    fn sync_status(&self, accounts: Vec<AccountId>);
    fn index_progress(&self, progress: Vec<IndexProgress>);
    fn label_catalog_changed(&self, account: AccountId);
    fn unread_badge(&self, count: u64);
}
```

Request structs replace the IPC schemas, but keep their limits: they also bound the work. Examples: 5000 threads per bulk action, 100 attachments, 25,000,000 bytes per message (`src/shared/ipc/mail.ts:261-289`), 2 MiB per inline image and 8 MiB in total (`src/shared/attachments.ts:9-10`).

### 6.7 `kisa-send`

- **Message building** (`E/outgoing-message.ts`): Bcc only in the Sent copy and the envelope. 39 UTF-8 bytes per encoded word, base64 lines of 76, CRLF. Control characters are removed before a header is written. A Message-ID that fails its pattern is dropped. Attribution dates use `Jan 1, 1970, 12:00 AM` in the local zone, with a plain space (checked in Node 26; Electron's ICU not checked).
- **Sent copy** (`E/mail-send.ts:123-252`): Kisa appends one for iCloud and generic accounts; Gmail and Outlook file their own. Append is best effort and never turns a sent message into an error. Refresh Sent after 3 s and 15 s.
- **Unknown outcome is never retried.** Look for the Message-ID in sent mail instead (`:518`).
- **Undo send** (`M/held-sends.ts`): in memory. Only the window that sent can undo. Quit sends everything held and waits. A draft cannot be held twice.
- **Scheduled worker** (`M/scheduled-mail-worker.ts`): preparing, sending, then terminal. `sending` is written and committed before the first SMTP byte. A crash while preparing goes back to the queue; a crash while sending goes to the sent-mail lookup. Rate-limit delays 1, 2, 4, 8, 16, 32, 60 min, giving up after 24 h (`:15-16`, `:145-155`). Failure mapping: `M/scheduled-mail-delivery.ts:83-117`.
- **Attachments** (`M/outgoing-attachment-*.ts`, `M/draft-attachment-store.ts`): a file is identified by device, inode, birth time, modification time and size, and checked again after reading. Open with `O_NOFOLLOW | O_NONBLOCK`. App-owned copies: directories 0700, files 0600. The one-use 60 s capability tokens protected against the renderer and can go; the identity check and all limits stay. On Windows use volume serial and file index.

### 6.8 `kisa-services`

- **BIMI** (`M/sender-brand.ts`): only for mail Gmail authenticated, only the topmost `Authentication-Results` from `mx.google.com` (`M/sender-authentication.ts:132-179`), and DNS only after the reader allows remote images. Resolve, reject if **any** address is private, then connect to that exact address (`reqwest::ClientBuilder::resolve_to_addrs`, redirects off, follow at most 2 by hand with the same checks). 512 KiB, 10 s, `image/svg+xml`. Cache 24 h found, 1 h missing. Port the address block list (`:259-322`) as data with its tests; do not use `IpAddr::is_global`.
- **Logo rendering**: refuse unsafe SVG first (`:461-477`), then `resvg` with an empty image resolver so nothing external loads.
- **Notifications** (`M/new-mail-notifications.ts`): heading 64 bytes, body 128 bytes, sender text stripped of control characters. A one-time code is never shown. Read state is checked again before showing.
- **Saved attachments** (`M/attachment-filename.ts`, `M/download-mark.ts`): NFKC, no bidi or control characters, 180 UTF-16 units, reserved names prefixed. macOS `com.apple.quarantine` = `0081;<hex seconds>;Kisa;`; Windows `Zone.Identifier`.

### 6.9 `kisa-text`: JavaScript semantics

| JavaScript | Rust trap |
| --- | --- |
| `slice`, `length` count UTF-16 units | Snippet 200, filename limits, and `mail_body_codes.offset` are UTF-16. The offset is stored, so a byte offset would copy the wrong code. Provide `utf16_slice`, never splitting a surrogate pair |
| `\w`, `\b`, `\d` are ASCII | In `regex` they are Unicode. Write `(?-u:\b)`, `[0-9]`, `[A-Za-z0-9_]` |
| `(?<!\p{L})` | Needs `fancy-regex`; set its backtrack limit. Sender text is hostile |
| `\s` includes U+FEFF | Add it by hand |
| `localeCompare` | Used in `P/sync.ts:209`, `M/correspondent-cache.ts:58`, `E/mail-store.ts:111` |

Code detection (`E/body-code.ts`): text 1600 characters, HTML 64 KiB, 600 tags, depth 48. It prefers no code over a wrong one. `T/mail-code.test.ts` (25 tests) is the specification.

### 6.10 `kisa-demo`

`--demo` runs the real engine on four in-memory accounts (`docs/architecture/demo-mode.md`). The profile is a new temporary directory, removed at exit. **If the profile path cannot be switched, the app must refuse to start** (`MM/demo/demo-profile.ts`). The server offers neither IDLE nor CONDSTORE. `demo-mailbox.ts` is 1,695 lines of content: export it once to JSON with a throwaway script and embed it, rather than translating it by hand. Dates are offsets from start-up.

## 7. Tests to port

Counts are `it`/`test` calls. Port the tests with the module; several contracts exist only there.

| Work package | Test files (count) |
| --- | --- |
| WP2 text | `message-text` 11, `mail-search-match` 6, `mail-code` 25, `attachment-filename` 2, `mail-reply-recipients` 9 |
| WP3 mail rules | `packages/mail/tests`: `dialects` 14, `headers` 9, `labels` 2, `listing` 10, `mime-structure` 7, `text-decoding` 7 |
| WP1 database | `database-encryption` 3, `database-key` 2, `database-migrations` 14, `database-path` 3, `database-recovery-key` 5, `database-runtime` 3, `database-import` 31 |
| WP4 store | `mail-store-plans` 11 (EXPLAIN QUERY PLAN), `mail-store-writes` 7, `mail-store-copy-origins` 2, `mail-thread-page` 12, `mail-unread-labels` 9, `mail-search` 10, `sender-trust` 2 |
| WP5 IMAP | `imap-close` 3, `imap-expunge` 4, `imap-mailbox-roles` 3, `imap-status` 7, `imap-uid-validity` 5, `imap-watch` 11 |
| WP6 SMTP | `smtp-transport` 5 |
| WP7 engine | `mail-engine-actions` 3, `-bulk` 9, `-convergence` 13, `-drift` 11, `-failed-pass` 11, `-flags` 8, `-hidden-mail` 4, `-labels` 16, `-missing-roles` 3, `-mutations` 39, `-open-thread` 12, `-progress` 3, `-sync` 20, `-trashed-conversation` 12, `-watch` 27; `mail-sessions` 5, `account-worker` 28, `account-credentials` 12, `account-mail-work-supervisor` 5, `disconnect-account` 2, `mail-index-ipc` 3 |
| WP8 send | `mail-send` 8, `mail-send-undo` 6, `held-sends` 8, `outgoing-message` 6, `mail-drafts` 7, `mail-draft-database` 1, `draft-attachment-store` 3, `outgoing-attachment-authorizations` 14 (limits and identity only) |
| WP9 scheduled | `scheduled-mail-worker` 19, `-save` 21, `-database` 4, `-lifecycle` 8, `-attachments` 7, `-transitions` 3, `-claim-pages` 1, `-keyed-serial` 2, `-ipc` 7 (bounds and previews only) |
| WP10 services | `sender-brand` 24, `new-mail-notifications` 19, `attachment-actions` 4, `download-mark` 2 |
| WP11 demo | `demo-mode` 16 |
| Other specs | `microsoft-account` 11, `microsoft-oauth` 11, `password-account` 29, `account-setup-ipc` 29, `mail-account-presets` 10, `signature-images` 5, `mail-remote-images` 12, `quoted-html` 13, `quoted-text` 23 |
| No longer applies | `database-process-client` 8, `scheduled-mail-methods` 6, `scheduled-mail-preload` 4: they test process boundaries |

Fixtures to port first: `T/fixtures/fake-imap-server.ts` (892 lines), `fake-smtp-server.ts`, `mail-engine-harness.ts`, `rows.ts`.

New tests that Rust needs: golden message ids from the TypeScript dialect; a database written by Node and opened by Rust, kept as a small synthetic fixture with a dummy key; a property test that random bytes never panic `wire` and never exceed its limits; a label literal inside `X-GM-LABELS`.

## 8. Work packages

Each owns its files alone. Sizes are the TypeScript line counts replaced, as a guide to effort.

| WP | Owns | Needs | Replaces | Done when |
| --- | --- | --- | --- | --- |
| **0 Skeleton** | `native/Cargo.toml`, every crate's `Cargo.toml` and empty `lib.rs`, `third_party/libsqlite3-sys`; all of `kisa-mail/{ids,errors,session,smtp,store}.rs` | none | ~900 | Workspace builds; ports are fixed. **One agent, first** |
| **1 Database** | `kisa-db` | 0 | ~1,900 | Opens the Node-made fixture; import tests pass |
| **2 Text** | `kisa-text` | 0 | ~600 | `mail-code` passes |
| **3 Mail rules** | rest of `kisa-mail` except sync, mutations, watch | 0, 2 | ~1,500 | Golden ids match |
| **3b Sync** | `kisa-mail/{sync,mutations,watch}.rs` | 3 | ~2,600 | Compiles against the ports; behaviour proven in WP7 |
| **4a Store writes** | `kisa-store/{sql,store,projections,message_content,inline_images}.rs` | 1, 3 | ~2,700 | Plan and write tests pass |
| **4b Store reads** | `kisa-store/{reads,search,correspondents,trusted_senders,brands}.rs` | 1, 2 | ~1,700 | Page, search and count tests pass |
| **5 IMAP** | `kisa-imap` | 0 | ~1,000 plus imapflow | IMAP tests and wire property test pass |
| **6 SMTP** | `kisa-smtp` | 0 | ~330 | Unknown outcome is proven at each cut point |
| **7a Fixtures** | `kisa-engine/tests/support/*` | 0 | ~1,200 | Fake server speaks the port and the wire |
| **7 Engine** | `kisa-engine/src` | 3b, 4a, 4b, 7a | ~2,700 | Convergence tests pass |
| **8 Send** | `kisa-send/{outgoing_message,mail_send,held_sends,attachments}`, `kisa-store/drafts.rs` | 1, 2 (drafts, builder); 7 (sending) | ~3,000 |  |
| **9 Scheduled** | `kisa-send/scheduled/*`, `kisa-store/scheduled.rs` | 8 | ~3,900 | Restart in every state behaves as in 6.7 |
| **10 Services** | `kisa-services` | 2, 7 (events) | ~1,900 |  |
| **11 Demo** | `kisa-demo` | 0, 2 | ~2,900 | Demo servers pass the same port tests as WP5 |

Order:

1. WP0 alone.
2. In parallel: 1, 2, 5, 6, 7a. Then 3 and 11 as soon as 2 lands.
3. In parallel: 3b, 4a, 4b, and the builder and drafts part of 8.
4. WP7. **Milestone: demo mode syncs, lists, searches and acts, headless.** The UI can use the real engine from here.
5. In parallel: 8, then 9; and 10.

WP0 declares every module in each `lib.rs`, so later agents do not edit shared files. Dependencies are added only in WP0's workspace table; a later need is a request to the coordinator.

## 9. Open questions and limits of this plan

- **Not read in detail:** `MM/auth/microsoft-oauth.ts`, `microsoft-account.ts`, parts of `password-account.ts`, `account-setup-window.ts`, and the activation half of `MM/database-import.ts`. The sign-in flow must be covered by another spec; this plan needs from it only "open and seal a credential" and "get an access token".
- **HTML mail display** is outside this plan. The store returns the same HTML as today. Sanitizing, remote-image blocking and rendering belong to the UI specs.
- **No server was contacted.** The IMAP and SMTP design comes from source and from parser tests. Before release, test one account on each provider, with the developer's permission.
- **Performance is not measured** for a mailbox-sized file under two connections.
