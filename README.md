# Kisa

**A fast, local-first mail client for Gmail, iCloud, and other IMAP accounts, built for the desktop.**

Kisa caches and indexes mail locally for fast search, handles multiple accounts, each connected over IMAP and SMTP with an app password, and isolates untrusted content behind a narrow Electron security boundary.

> Kisa is under active development.

## Download

Download the latest release:

| Platform | Download |
| --- | --- |
| macOS (Apple silicon) | [DMG](https://github.com/davutac/kisa/releases/latest/download/Kisa-mac-arm64.dmg) |
| Windows | [Installer](https://github.com/davutac/kisa/releases/latest/download/Kisa-windows-setup.exe) |
| Linux | [AppImage](https://github.com/davutac/kisa/releases/latest/download/Kisa-linux-x86_64.AppImage) |

See the [latest release](https://github.com/davutac/kisa/releases/latest) for release notes and checksums.

## Add an account

Every account connects in Kisa's **Add account** window, which first asks for the provider: Gmail, Apple (iCloud Mail), Outlook, or any other IMAP provider. Gmail, Apple and Outlook need only your name, address and sign-in; Other also asks for your provider's IMAP and SMTP server settings. Most sign in with an app password: a separate password your provider issues for one app, not the password you sign in to its website with. Outlook signs in with Microsoft in your browser instead. Kisa checks the sign-in against the mail servers before saving it, encrypted, on your device. Kisa runs no server of its own.

- **Gmail** (`gmail.com`, `googlemail.com`, or a Google Workspace domain): turn on 2-Step Verification for your Google Account, then create an app password at [myaccount.google.com/apppasswords](https://myaccount.google.com/apppasswords). Google shows it in groups of four; paste it with or without the spaces. Google doesn't offer app passwords to accounts that use only security keys for 2-Step Verification, to work, school or other organization accounts, or to accounts with Advanced Protection ([Google's help](https://support.google.com/accounts/answer/185833)), so those accounts can't connect to Kisa for now.
- **Apple** (`icloud.com`, `me.com`, `mac.com`): create an app-specific password as [Apple describes](https://support.apple.com/en-us/102654).
- **Outlook** (`outlook.com`, `hotmail.com`, `live.com`, `msn.com` and their country domains, or a Microsoft 365 work or school address): choose **Sign in with Microsoft** and finish in your browser. Outlook.com has IMAP off by default: turn it on under **Settings › Mail › Forwarding and IMAP** first. For a Microsoft 365 address, your organization may need to allow Kisa, or have sending from mail apps turned off.
- **Other** (any other address, including an iCloud+ custom domain): create an app password with your provider, then enter its IMAP and SMTP servers. Kisa offers TLS and STARTTLS only.

The optional Name is the sender name your outgoing mail carries; change it any time under **Settings**, on the account's page. Disconnecting an account deletes its sign-in and everything Kisa cached for it on this device; revoke the app password, or Kisa's access to your Microsoft account, in your provider's settings if you no longer want it to work.

## Why Kisa

I started Kisa when Notion announced that [Notion Mail will shut down on September 22, 2026](https://www.notion.com/help/notion-mail-inbox-is-going-away-what-to-do-next). Rather than return to Gmail in a browser, I began building the fast, keyboard-first client I wanted.

- **Mailbox-scale performance.** Local caching, full-text search, virtualized lists, and resumable indexing keep large mailboxes responsive.
- **Recoverable spam.** A dedicated Spam mailbox surfaces newly classified mail without adding notifications or Inbox noise. **Report spam** moves a conversation there, with Undo, and leaves your own replies in Sent; **Not spam** returns false positives to Inbox.
- **Customizable shortcuts.** Press `?` in your mailbox or open **Settings → Shortcuts** to find, change, add or remove a shortcut. Move through mail with `J` and `K`, open with `L`, and return with `H`. Press `S` to star, `E` to archive, `C` to compose or `/` to search. In a conversation, `R` replies, `A` replies to all and `F` forwards. The familiar `⌘R` or `Ctrl+R` also works, with `Shift` for Reply all. Changes apply across accounts on this device. [See the defaults and how conflicts work](docs/architecture/hotkeys.md).
- **Undo send.** A sent message waits a few seconds, 10 by default and set in Settings, so you can take it back; quitting Kisa sends it at once.
- **Privacy by default.** App passwords and Microsoft sign-ins are sealed in the main process and never reach the mail window, and the local database is encrypted. Message HTML is isolated, and remote images are blocked until allowed.
- **Built for multiple accounts.** Caches, indexes, sync state, and mutations stay account-scoped, with an All Accounts view across them.

## Tech stack

| Area | Technology |
| --- | --- |
| Desktop | [Electron](https://github.com/electron/electron) |
| Interface | [React](https://github.com/react/react), [TypeScript](https://github.com/microsoft/TypeScript), [Tailwind CSS](https://github.com/tailwindlabs/tailwindcss), [ui-sdk](https://ui-sdk.dev) |
| Application runtime | [Effect](https://github.com/Effect-TS/effect) |
| Routing and state | [TanStack Router](https://github.com/TanStack/router), [Zustand](https://github.com/pmndrs/zustand) |
| Local data | [better-sqlite3-multiple-ciphers](https://github.com/m4heshd/better-sqlite3-multiple-ciphers), [Drizzle ORM](https://github.com/drizzle-team/drizzle-orm), FTS5 |
| Mail transport | IMAP with [ImapFlow](https://github.com/postalsys/imapflow), SMTP with [Nodemailer](https://github.com/nodemailer/nodemailer) |
| Tooling | [Bun](https://github.com/oven-sh/bun), [Turborepo](https://github.com/vercel/turborepo), [Vite](https://github.com/vitejs/vite), [Vitest](https://github.com/vitest-dev/vitest), [Ultracite](https://github.com/haydenbleasel/ultracite) |

## Architecture

Privileged capabilities stay in Electron's main process. The sandboxed renderer accesses them only through the typed `window.desktopBridge`; Effect Schema validates every IPC request, result, and event.

Synchronous database work runs in a utility process, keeping Electron's main thread unblocked. Mail sync and indexing are bounded, resumable, and yield to foreground actions.

```text
React feature or hook
  -> renderer platform adapter
  -> typed preload bridge
  -> schema-validated Electron IPC
  -> main-process service
     -> mail server over IMAP and SMTP, or
     -> database utility process -> SQLite
```

See the [desktop architecture](docs/architecture/desktop.md) and the [mail engine](docs/architecture/mail-engine.md) for details, and [demo mode](docs/architecture/demo-mode.md) for running the app on sample mail.

## Repository

- `apps/desktop` — Electron main, preload, database process, and React renderer.
- `packages/database` — database client, runtime, schemas, and migrations.
- `packages/mail` — the mail engine: provider dialects, sync, changes, MIME planning, and the IMAP, SMTP and store ports.
- `docs/architecture` — current architecture and feature contracts.

## Run from source

Bun 1.4.5 is pinned through `packageManager`. It installs dependencies and runs scripts; Electron, Vite, Vitest, and the compiler still run on Node.js, so both must be installed (CI uses Node.js 24). Run scripts as `bun run <script>`: bare `bun test`, `bun build`, and `bun check` are Bun's own test runner, bundler, and typechecker, not Kisa's scripts.

`bunfig.toml` keeps installs isolated, so each package sees only the dependencies it declares, and holds back any version published less than a day ago. The packages Kisa upgrades on release day are exempt and listed there by exact name, because Bun matches no globs. Install scripts run only for the packages in `trustedDependencies`.

Dependency versions live in the `workspaces.catalog` of the root `package.json`. Effect and `@effect/vitest` use the same stable v4 release (currently 4.2.1) with Vitest 5. Astro's checker uses the separate TypeScript 6 catalog because it requires the JavaScript compiler API. Upgrade `@effect/tsgo`, TypeScript, Oxlint, and `oxlint-tsgolint` together after checking the matching patch artifacts.

The verified compiler and lint toolchain is `@effect/tsgo` 0.78.0, TypeScript 7.0.2, Oxlint 1.97.0, `oxlint-tsgolint` 7.0.2009, and Ultracite 8.3.2. `effect-tsgo patch` in that release accepts Oxlint 1.96.0 and 1.97.0, and only `oxlint-tsgolint` 7.0.2009; Ultracite 8.3.2 needs Oxlint 1.95.0 or later. Bun cannot exclude packages from an update: a plain `bun update` stays inside the catalog's ranges and leaves these exact pins alone, but `bun update --latest` rewrites every catalog entry, including this cohort and Astro's TypeScript 6. Do not run it; move other packages with a plain `bun update` or by editing their catalog entries. Each tsconfig allows only the unstable Effect modules its code uses (`effect/rpc`, `effect/workers`, and `@effect/vitest`), so any other unstable API still fails the typecheck. Ultracite 8 adds React Compiler diagnostics; the [desktop architecture](docs/architecture/desktop.md#renderer-organization-and-routing) describes the renderer patterns they require. The migration added line-level suppressions, each with its reason, for intentional effect triggers, TanStack Virtual, the store-once idiom, and one buffer synchronized from other windows. `no-redeclare` is off because schema values share names with their `typeof X.Type` aliases.

OpenCode uses the 2.5.1 client and requires an OpenCode 2.2 or later service. Scoped overrides keep its Effect peer and schema/protocol dependencies on the workspace Effect catalog; they are keyed by exact version, so re-key them whenever the client moves or OpenCode quietly pulls its own Effect. See [AI writing](docs/architecture/ai-writing.md) for provider lifecycle and isolation details.

```bash
bun install
bun run dev
```

To run only the desktop:

```bash
bun run --cwd apps/desktop dev
```

Outlook accounts need Kisa's Microsoft Entra client ID at build time: copy `apps/desktop/.env.example` to `apps/desktop/.env.local` and fill in `MAIN_VITE_MICROSOFT_CLIENT_ID`, or set it in the shell. Without it, everything else works and Microsoft sign-in is not offered. Release builds take it from the `MICROSOFT_CLIENT_ID` secret of the GitHub `Prod` environment.

Development uses `<userData>/database/mail.dev.sqlite` and its own sealed key, separate from the installed app's `mail.sqlite` database and key. Databases from before the mail engine (`app.sqlite`, `app.dev.sqlite`) are left as they are and never opened. When one exists, the sign-in screen notes that Kisa starts fresh and everything needs setting up again, for as long as that file is on disk.

Running from source needs no provider setup: accounts connect with an app password as described in [Add an account](#add-an-account).

To see Kisa with sample mail and no account, start it in demo mode:

```bash
bun run --cwd apps/desktop dev:demo
```

It shows four made-up accounts, one each on Gmail, iCloud, Outlook and another IMAP server, in a profile of its own that is removed at quit, connects to no mail server, and can run beside a normal Kisa. A packaged build takes the same `--demo` switch. See [demo mode](docs/architecture/demo-mode.md).

Auto-update is off when running from source. To see the sidebar's update button go through its states anyway, start with `KISA_SIMULATE_UPDATE=1 bun run --cwd apps/desktop dev`: a pretend update to 99.0.0 appears a few seconds after launch and can be downloaded and "installed" without contacting the update server or changing the app.

## Verification

Run all checks with:

```bash
bun run check
bun run typecheck
bun run test
bun run build
```

## Packaging and releases

Build packages with `bun run build:mac`, `bun run build:win`, or `bun run build:linux`. `bun run build:unpack` creates an unpacked app.

Electron Builder packages the compiled desktop app in `out/`, runtime resources and production dependencies. Database migrations ship separately in `resources/database/drizzle`. Build output in `dist/` stays outside the app, even when the installer uses a different output directory.

To build a signed production app and install it in `/Applications` on this Mac, run `scripts/install-mac.sh` (add `--notarize` to require notarization). See [macOS signing](docs/releasing/macos-signing.md#installing-a-signed-build-on-this-mac).

Release by exact version or bump type:

```bash
bun run release patch
bun run release 0.1.0
```

The helper requires a clean tree, runs checks, updates `apps/desktop/package.json` and the version `bun.lock` records for it, commits, tags, and pushes unless `--no-push` is supplied.

## Inspiration

Kisa borrows [T3 Code's](https://github.com/pingdotgg/t3code) narrow, typed Electron boundaries, adapted to a local-first mail client without its server and RPC layer. See the [detailed comparison](docs/research/t3code-electron-architecture.md).

## License

Kisa is [MIT licensed](LICENSE).
