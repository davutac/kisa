# Kisa

**A fast, local-first mail client for Gmail, iCloud, and other IMAP accounts, built for the desktop.**

Kisa reads mail over IMAP, sends over SMTP and indexes messages on your device.
Search works offline for cached mail. You can use one account at a time or read
them together in All Accounts.

## Download

| Platform | Download |
| --- | --- |
| macOS (Apple silicon) | [DMG](https://github.com/davutac/kisa/releases/latest/download/Kisa-mac-arm64.dmg) |
| Windows (x64) | [Installer](https://github.com/davutac/kisa/releases/latest/download/Kisa-windows-setup.exe) |
| Linux (x64) | [AppImage](https://github.com/davutac/kisa/releases/latest/download/Kisa-linux-x86_64.AppImage) |

Windows uses [WebView2](https://developer.microsoft.com/microsoft-edge/webview2/) to display messages.
Install it if missing. The Windows installer is unsigned.

Linux needs glibc 2.35 or later and WebKitGTK. Install `libwebkit2gtk-4.1-0` on Debian
or Ubuntu, `webkit2gtk4.1` on Fedora, or `webkit2gtk-4.1` on Arch.

See the [latest release](https://github.com/davutac/kisa/releases/latest) for release notes and checksums.

## Add an account

Choose a provider in **Add account**. Enter your email address and, optionally,
the name recipients should see. You can change that name in Settings.

- **Gmail and Google Workspace** — Enable 2-Step Verification and create a
  [Google app password](https://myaccount.google.com/apppasswords). Paste it with or
  without spaces. If your account cannot create one, see [Google's help](https://support.google.com/accounts/answer/185833).
  Kisa also needs All Mail visible in IMAP.
- **Apple** — For `icloud.com`, `me.com` and `mac.com`, use an
  [app-specific password](https://support.apple.com/en-us/102654).
- **Outlook and Microsoft 365** — Choose **Sign in with Microsoft** and finish in your
  browser. For Outlook.com, enable IMAP under **Settings → Mail → Forwarding and IMAP**.
  A work or school account may need administrator approval and SMTP access.
- **Other** — For other IMAP accounts, including iCloud+ custom domains, enter an app
  password and both server settings. Kisa supports TLS and STARTTLS.

Kisa checks both servers before saving the sign-in. Disconnecting removes the local
sign-in, cached mail, drafts and scheduled messages for that account. Revoke the app
password or Microsoft access separately in your provider's settings.

## Features

- **Keyboard navigation.** Press `?` for **Settings → Shortcuts**. Move with `J` and
  `K`, open with `L` and return with `H`. Press `C` to compose or `/` to search.
  [See the defaults and customize shortcuts](docs/architecture/hotkeys.md).
- **Local search.** [Resumable indexing](docs/architecture/mail-engine.md#sync)
  makes senders and subjects searchable while message bodies download.
- **Spam recovery.** Report spam leaves your own replies in Sent. Use **Not spam**
  to restore a conversation.
- **Delivery controls.** [Undo send](docs/architecture/undo.md#undo-send) holds a message
  for 10 seconds by default. Quitting releases held mail immediately.
  [Scheduled mail](docs/architecture/scheduled-mail.md) waits until Kisa is running and online.
- **Privacy.** Kisa encrypts its database, seals credentials with a system-protected key
  and blocks remote images until allowed. [AI features](docs/architecture/ai-writing.md)
  share the relevant mail content with the provider you select.

## Tech stack

| Area | Technology |
| --- | --- |
| App | [Rust](https://github.com/rust-lang/rust) on [Rune](https://github.com/anomalyco/rune), which draws the interface |
| HTML | Isolated system web views for messages and signature previews |
| Local data | SQLite with [SQLite3 Multiple Ciphers](https://github.com/utelle/SQLite3MultipleCiphers), FTS5 |
| Mail transport | Kisa's own IMAP and SMTP clients on [Tokio](https://github.com/tokio-rs/tokio) and [rustls](https://github.com/rustls/rustls) |
| Website | [Astro](https://github.com/withastro/astro), [React](https://github.com/react/react), [Tailwind CSS](https://github.com/tailwindlabs/tailwindcss) |
| Tooling | Cargo, [Bun](https://github.com/oven-sh/bun) |

## Repository

- `app` — the app, a Cargo workspace. [Its README](app/README.md) explains the crates and what must hold.
- `website` — the public site, built with Astro.
- `docs/architecture` — [how Kisa behaves](docs/architecture/README.md), feature by feature.
- `docs/research` — dated investigations.

## Run from source

Kisa runs on macOS 13 and later, Windows 10 and later, and Linux. It needs Rust, which `app/rust-toolchain.toml` pins, and Bun, which installs the tools around it and runs the scripts. SQLite comes from its author's repository as a Git submodule, which `bun install` fetches; without Bun, `git submodule update --init` does.

On Windows, Rust needs Microsoft's C++ build tools. On Ubuntu or Debian, `app/scripts/linux-packages.sh` installs the libraries the build needs.

```bash
bun install
bun run dev:demo
```

That shows sample mail in a temporary profile and connects to no mail server. See [demo mode](docs/architecture/demo-mode.md). `bun run dev` starts with a development mailbox of its own, apart from an installed Kisa's.

For Microsoft sign-in, set `MAIN_VITE_MICROSOFT_CLIENT_ID` in the shell or
`app/.env.local` before building. See the [app build notes](app/README.md#packaging).

## Verification

Run the repository scripts from the root with `bun run`. Bare `bun test` and
`bun build` invoke Bun's built-in commands.

```bash
bun run check
bun run typecheck
bun run test
```

## Packaging and releases

`bun run build` packages the app for the system it runs on, into `app/target/bundle`: `Kisa.app`, a setup file or an AppImage. To build a signed one and install it in `/Applications` on this Mac, run `scripts/install-mac.sh`. See [macOS signing](docs/releasing/macos-signing.md).

Release by exact version or bump type:

```bash
bun run release patch
```

The helper requires a clean tree, updates the version in `app/Cargo.toml` and `Cargo.lock`, runs checks, commits, tags, and pushes unless `--no-push` is supplied. The tag makes GitHub build the app for all three systems, notarize the one for macOS, and publish the release.

## Inspiration

Kisa's use of command-line AI tools is adapted from [T3 Code](https://github.com/pingdotgg/t3code).

## License

Kisa is [MIT licensed](LICENSE).
