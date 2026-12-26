# Kisa

Kisa is a minimal, local-first desktop mail client for Gmail, iCloud, and other IMAP accounts, built in Rust on Rune, with SQLite. It runs on macOS, Windows and Linux.

## What Kisa Must Not Compromise

### 1. A calm, minimal mail experience

Kisa should make reading and acting on mail feel obvious. Prefer a small, coherent interaction model over adding controls, modes, or abstractions. Preserve native desktop expectations, keyboard access, useful loading and empty states, and clear feedback for destructive or remote actions.

### 2. Responsiveness at mailbox scale

Users notice slow startup, a blocked window, jumping thread selection, and stale mail immediately. Keep SQLite, network and file work off the interface's thread, virtualize long lists, avoid redrawing what did not change, and keep foreground mail actions ahead of background indexing. Backfills and synchronization must remain bounded, resumable, and safe to interrupt.

### 3. Privacy by default

Email is hostile, private input. Credentials stay sealed and never reach the interface. Message HTML stays isolated, remote images remain blocked until the user permits them, and links and attachments are handled through narrow capabilities. Never trade these properties for convenience.

### 4. Correctness across accounts and restarts

Kisa is multi-account and local-first. Every mailbox, cache, index, progress record, event, and mutation must be scoped to the correct account. Work should survive restarts without skipping data, duplicating user-visible state, or silently diverging from Gmail.

## Working Approach

Understand the real constraint, then implement the smallest model that makes the correct behavior unsurprising. Do not preserve complexity solely because it exists, and do not introduce machinery for hypothetical needs. Measure before optimizing, but treat obvious blocking of the interface's thread, unbounded work, and mailbox-scale loops in it as design problems rather than future cleanup.

These are strong defaults, not a substitute for the developer's explicit direction. If a rule conflicts with the task, explain the conflict before departing from it.

## Glossary

- **user**: the person reading and managing mail in Kisa.
- **account**: one connected mail account, identified internally by its email.
- **thread**: a conversation containing one or more messages: Gmail's own thread, or one built from `References` for other providers.
- **mailbox**: the visible, account-filtered thread collection in the interface.
- **cache**: the local SQLite representation used for fast mailbox reads.
- **index**: the resumable background work (the skeleton walk, then bodies) that caches and indexes the whole mailbox for local search.
- **service**: `KisaService` in `kisa-contracts`, everything the interface may ask for.
- **Electron app**: Kisa up to 0.2.4, which this app replaced. Its code is in the history up to `eefa09d2`.
- **app password**: the provider-issued password an account signs in to IMAP and SMTP with, typed once into the Add account window and kept sealed.
- **Microsoft sign-in**: how an Outlook.com or Microsoft 365 account connects, since Microsoft's servers take no passwords: OAuth in the system browser, yielding a refresh token kept sealed.

## Sharp Edges

1. **Do not damage live mail data.** A release build opens the user's real mailbox: `~/Library/Application Support/kisa/database/mail.sqlite` where the Electron app left one, else the one in `com.kisa.app` beside it. Start a release build only with `--demo` unless the developer asks for the real mailbox. A development build has its own mailbox in `com.kisa.app.dev`. Never delete, reset, migrate by hand, or open a real database read-write outside Kisa. Tests must use temporary databases. Do not connect or disconnect accounts, send mail, trash mail, or change read state in a real account unless the developer explicitly asks.
2. **Do not expose secrets or message content.** Never print, commit, fixture, screenshot, or paste real app passwords, OAuth codes or tokens, encrypted credential blobs, private email bodies, or the contents of local app data. Redact boundary errors and logs.
3. **Do not kill by pattern.** Never use `pkill -f` or a name/path match that can select unrelated processes. Stop only a PID captured from a process you started, or a verified listener owning the exact port you started.
4. **Do not mutate external infrastructure casually.** `deploy`, the release helper, tags, pushes, GitHub releases, and changes to a real mail account require an explicit request.

## Check Every Applicable Path

The common Kisa defect is a change that works in one view or account but leaves another path stale. Before calling a feature complete, decide which of these apply:

- **Interaction paths.** Mouse controls, keyboard commands, focus behavior, accessible labels, tooltips, and settings must describe and invoke the same behavior. Central hotkey definitions live in `kisa-ui/src/hotkeys`; do not handle product commands anywhere else.
- **Account views.** Check one selected account, All Accounts, account switching, disconnected accounts, and two accounts with colliding message or thread ids. Persisted and in-memory keys must include account identity where needed.
- **Mail state.** Consider the local cache, FTS search, the foreground IMAP result, incremental sync, the background skeleton and body work, unread badge, events to every window, and optimistic UI. A mutation is incomplete if another mounted view stays stale.
- **The service boundary.** A new request or event needs its contract in `kisa-contracts`, its implementation in `kisa-services`, and its sample in `kisa-fake`.
- **Lifecycle states.** Startup, no accounts, loading, empty, partial index, offline/error, retry, cancellation, disconnect, quit, restart, and packaged paths should remain coherent.
- **Reverse states.** If a behavior can be entered, define how it is exited and observed. Mark read needs mark unread; trust sender needs account cleanup; optimistic state needs rollback or authoritative refresh.
- **Privacy surfaces.** Treat sender-controlled headers, HTML, URLs, filenames, MIME structure, and image sources as untrusted at every boundary.
- **Documentation.** User-visible behavior, architecture decisions, schema invariants, hotkeys, indexing, and release changes belong in the relevant `README.md` or `docs/` document.

## Repository Shape

- `app` - the app, a Cargo workspace. Its `README.md` lists the crates, commands, and what must hold.
- `website` - the public site, a Bun workspace package built with Astro. Dependency versions live in the catalog of the root `package.json`; `bun.lock` is the only lockfile outside `app`.
- `docs/architecture` - how Kisa behaves, feature by feature. Its `README.md` links to the feature guides and the service boundary.
- `docs/research` - dated research and rationale, not necessarily current product behavior.

## Commands

From the root, always as `bun run <script>`: bare `bun test` and `bun build` are Bun's own.

- Install: `bun install`, which also fetches the Git submodule in `app/third_party`; CI uses `bun install --frozen-lockfile`.
- Start with sample mail and no account: `bun run dev:demo`. Demo mode uses a temporary profile and in-memory mail servers, so it never opens a real database; see `docs/architecture/demo-mode.md`.
- Start with the development mailbox: `bun run dev`.
- Full verification: `bun run check` (format and lint), `bun run typecheck` (the website), and `bun run test`.
- Apply formatting: `bun run fix`.
- Package: `bun run build`.
- On GitHub: a push to a branch checks the app on Linux only, and `main` on all three systems. For a change that differs between systems, check a branch on all three with `gh workflow run ci.yml --ref <branch>`; add `-f only_messages=true` to check no more than how messages are shown. The website is checked by itself.
- Free disk space: build folders grow to tens of gigabytes. Run `cargo clean --profile dev` and `cargo clean --release` in `app` now and then. A plain `cargo clean` also deletes the packaged app in `target/bundle`.

In `app`, test one crate with `cargo test -p <crate>`, and message display with `cargo run -p kisa-webview --example message_checks`.

Start with the smallest proof that exercises the changed behavior, then widen verification in proportion to risk. Do not use a real mail account, browser automation, or the running app as a test fixture without explicit permission.

## Code Rules

- The interface (`kisa-ui`) knows only `kisa-contracts`. It never reaches the engine, the database, the network or files itself, and nothing in it blocks.
- Read `app/crates/kisa-kit/README.md` before drawing anything, and `app/crates/kisa-ui/README.md` before touching a screen. Controls, colors and motion come from `kisa-kit`.
- Hotkey commands, scopes, display, and collision validation are centralized in `kisa-ui/src/hotkeys`. Follow `docs/architecture/hotkeys.md`.
- `kisa-mail` holds the engine's rules and ports. Keep sockets, SQLite and Rune out of it. See `docs/architecture/mail-engine.md`.
- `unsafe` is denied. The exceptions are the calls to macOS and Windows, nearly all of them in `kisa-webview`; the others to Windows are in `kisa-windows`.
- Take only popular, established packages from crates.io, in code as well as in builds. When there is none, write the little that is needed, or add the author's own repository as a Git submodule in `app/third_party`, at a release. Never commit other people's code itself.
- What differs between systems goes in one module per system behind one interface, as `kisa-webview` and `kisa-updates` do it. Compile for all three before calling a change there done.
- Rune is pinned to one revision; `app/README.md` lists what to look at again when moving it.
- Expected failures are typed errors. A refused sign-in, throttling, a lost connection, a rejected or unknown send outcome, malformed MIME, and store failure stay distinct. Do not collapse them into a misleading generic success or retry loop.
- Comments should explain ownership, invariants, or non-obvious tradeoffs, not narrate line-by-line behavior.

## Database Rules

- Migrations are the SQL files in `app/crates/kisa-db/migrations`, listed in `migrate.rs`. Never change one that has shipped: its hash is recorded in every database.
- **Migrations may only add.** An update that does not start is taken back, and users may return to 0.2.4, so an older app must go on working with the database.
- Preserve composite account keys, foreign-key cleanup, transaction boundaries, FTS synchronization, and keyset ordering invariants.

## Credentials and Mail Content

- Keep mail work account-scoped. Foreground operations get their own connection and take priority over background work; progress and data writes that guarantee resume safety belong in the same transaction. Disconnect must cancel account work before deleting all account credentials, cached mail, index rows, progress, settings, and trust.
- An account signs in to IMAP and SMTP with an app password, or through Microsoft sign-in where the provider takes no passwords (Outlook.com and Microsoft 365). Either is stored sealed with a key from the keychain. Never put a password, token, or credential blob in a URL, log, `Debug` output, event, or test fixture. The app password a user types into the Add account window goes to the service once; it is never returned, echoed in an error, or kept in the interface beyond its field.
- Microsoft sign-in opens Microsoft's page in the system browser, protects the flow with PKCE and a validated `state`, and receives the redirect on a temporary listener bound only to `127.0.0.1` on an operating-system-assigned port, closed when the sign-in ends however it ends. Only the refresh token is stored, sealed; access tokens are renewed from it and held in memory. Ask for the least scopes that IMAP and SMTP need. A sign-in service that is busy or unreachable is a connection failure, never a reason to ask the user to sign in again.
- Email HTML is hostile. Preserve the web view's isolation, with scripts off and every request blocked until the user allows images, sender-controlled URL checks, the external navigation policy, safe filenames, and the on-demand attachment boundary.

## Testing and Verification

- Behavior changes below the interface require focused tests in the owning crate. Prefer testing through the ports, with the in-memory servers of `kisa-demo`. The rules of `kisa-mail` are tested on the real store, in `kisa-store/tests/store_mail/engine`.
- Database tests use temporary directories and exercise migrations from an older schema when compatibility is involved. Check insert, update, delete, restart, and account isolation for cache/index changes.
- Mail synchronization tests must cover partial pages, duplicate/replayed work, cancellation or disconnect, rate-limit/reauth paths, and events when those behaviors change.
- Tests cover only what can lose, duplicate or mis-send mail, corrupt or mis-migrate the store, cross accounts, leak credentials and message content, or hide what a sender wrote: the mail engine, IMAP and SMTP, sending and scheduled sending, the database, sign-in and credentials, message privacy, and the splitting of a message from the earlier messages it quotes. Do not add tests for screens, their state, or the behavior behind settings, AI, updates or window chrome, and do not add a test that cannot fail or that fails only when another one does. Avoid timers or arbitrary sleeps as a way to make asynchronous tests pass.
- For a user-visible change, manually exercise the real app only when the developer requests or approves it. Report which account, lifecycle, and interaction paths were not exercised.

## Tooling, Documentation, and Releases

- `app` has rustfmt and Clippy. The website and scripts have no formatter or linter; `bun run typecheck` checks the website.
- Never run `bun update --latest`: it rewrites every catalog entry, including exact pins such as Astro's TypeScript 6. Use a plain `bun update` or edit catalog entries.
- Keep architecture docs aligned with implementation. `docs/research` preserves dated investigation; do not silently rewrite historical facts to describe a later design.
- Releases are signed and notarized. See `docs/releasing/macos-signing.md`. The bundle id, the signer, the executable's name `Kisa` `latest-mac.yml`, `latest.yml` and `latest-linux.yml` let the Electron app update into this one; do not change them.
- Never create a pull request, deploy, tag, publish, or run a release unless the developer explicitly asks.
- `bun run release [major|minor|patch|x.y.z]` requires a clean tree, updates only the version in `app/Cargo.toml` and `Cargo.lock`, runs `bun run check` unless `--skip-check`, commits `Release vX.Y.Z`, tags it, and pushes unless `--no-push` is supplied.
- Keep commits focused and written in plain language. UI changes should include before/after evidence when a pull request is requested; animation or timing changes are better demonstrated with a short recording.
