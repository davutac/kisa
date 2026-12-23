# Kisa

**A fast, local-first mail client for Gmail, iCloud, and other IMAP accounts, built for the desktop.**

Kisa caches and indexes mail locally for fast search, handles multiple accounts, each connected over IMAP and SMTP with an app password, and isolates untrusted content.

> Kisa is under active development.

## Download

Download the latest release:

| Platform | Download |
| --- | --- |
| macOS (Apple silicon) | [DMG](https://github.com/davutac/kisa/releases/latest/download/Kisa-mac-arm64.dmg) |
| Windows (x64) | [Installer](https://github.com/davutac/kisa/releases/latest/download/Kisa-windows-setup.exe) |
| Linux (x64) | [AppImage](https://github.com/davutac/kisa/releases/latest/download/Kisa-linux-x86_64.AppImage) |

On Windows, messages are shown by Microsoft's WebView2, which Windows 11 has and Windows 10 usually got with an update; otherwise [install it from Microsoft](https://developer.microsoft.com/microsoft-edge/webview2/). The installer is not signed, so Windows asks before it runs. On Linux, Kisa needs glibc 2.35 or later, as Ubuntu 22.04 has, and WebKitGTK for the messages: `libwebkit2gtk-4.1-0` on Debian and Ubuntu, `webkit2gtk4.1` on Fedora, `webkit2gtk-4.1` on Arch.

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
- **Privacy by default.** App passwords and Microsoft sign-ins are sealed with a key from the system's credential store, and the local database is encrypted. Message HTML is isolated, and remote images are blocked until allowed.
- **Built for multiple accounts.** Caches, indexes, sync state, and mutations stay account-scoped, with an All Accounts view across them.

## Tech stack

| Area | Technology |
| --- | --- |
| App | [Rust](https://github.com/rust-lang/rust) on [Rune](https://github.com/anomalyco/rune), which draws the interface |
| Messages | The system's web view, isolated, for the HTML of a message only |
| Local data | SQLite with [SQLite3 Multiple Ciphers](https://github.com/utelle/SQLite3MultipleCiphers), FTS5 |
| Mail transport | Kisa's own IMAP and SMTP clients on [Tokio](https://github.com/tokio-rs/tokio) and [rustls](https://github.com/rustls/rustls) |
| Website | [Astro](https://github.com/withastro/astro), [React](https://github.com/react/react), [Tailwind CSS](https://github.com/tailwindlabs/tailwindcss) |
| Tooling | Cargo, [Bun](https://github.com/oven-sh/bun), [Turborepo](https://github.com/vercel/turborepo), [Ultracite](https://github.com/haydenbleasel/ultracite) |

## Repository

- `apps/rune` — the app, a Cargo workspace. [Its README](apps/rune/README.md) explains the crates and what must hold.
- `apps/marketing` — the website.
- `docs/architecture` — [how Kisa behaves](docs/architecture/README.md), feature by feature.
- `docs/research` — dated investigations.

Up to 0.2.4 Kisa was an Electron app. Its code is in the history up to `eefa09d2`.

## Run from source

Kisa runs on macOS 13 and later, Windows 10 and later, and Linux. It needs Rust, which `apps/rune/rust-toolchain.toml` pins, and Bun, which installs the tools around it and runs the scripts. SQLite comes from its author's repository as a Git submodule, which `bun install` fetches; without Bun, `git submodule update --init` does.

On Windows, Rust needs Microsoft's C++ build tools. On Ubuntu or Debian, `apps/rune/scripts/linux-packages.sh` installs the libraries the build needs.

```bash
bun install
```

```bash
bun run dev:demo
```

That shows sample mail in a temporary profile and connects to no mail server. See [demo mode](docs/architecture/demo-mode.md). `bun run dev` starts with a development mailbox of its own, apart from an installed Kisa's.

Outlook accounts need Kisa's Microsoft Entra client ID when the app is built: put `MAIN_VITE_MICROSOFT_CLIENT_ID` in `apps/rune/.env.local`, or set it in the shell. Without it everything else works.

Run the scripts as `bun run <script>`: bare `bun test` and `bun build` are Bun's own.

## Verification

```bash
bun run check
```

```bash
bun run test
```

`bun run typecheck` checks the website.

## Packaging and releases

`bun run build` packages the app for the system it runs on, into `apps/rune/target/bundle`: `Kisa.app`, a setup file or an AppImage. To build a signed one and install it in `/Applications` on this Mac, run `scripts/install-mac.sh`. See [macOS signing](docs/releasing/macos-signing.md).

Release by exact version or bump type:

```bash
bun run release patch
```

The helper requires a clean tree, updates the version in `apps/rune/Cargo.toml` and `Cargo.lock`, runs checks, commits, tags, and pushes unless `--no-push` is supplied. The tag makes GitHub build the app for all three systems, notarize the one for macOS, and publish the release.

## Inspiration

Kisa's use of command-line AI tools is adapted from [T3 Code](https://github.com/pingdotgg/t3code).

## License

Kisa is [MIT licensed](LICENSE).
