# Kisa

[Rune](https://github.com/anomalyco/rune) draws the interface. The UI and mail engine
share a Rust process. The system web view isolates HTML. On Linux, a separate helper
hosts WebKitGTK.

Kisa through 0.2.4 used Electron. Commit `eefa09d2` contains that app and is the
reference for compatibility fixtures. See the [architecture guides](../docs/architecture/README.md)
for current behavior.

It runs on macOS 13 and later, on Windows 10 and later, and on Linux.

## Running it

The toolchain is pinned in `rust-toolchain.toml`. From this folder:

| To                                          | Run                                                     |
| ------------------------------------------- | ------------------------------------------------------- |
| Start with sample mail and no account       | `cargo run -p kisa-app -- --demo`                       |
| Start with a development mailbox            | `cargo run -p kisa-app`                                 |
| Test                                        | `cargo test --workspace`                                |
| Lint                                        | `cargo clippy --workspace --all-targets -- -D warnings` |
| Build what shows messages on Linux          | `cargo build -p kisa-message-view`                      |
| Check message display in a real web view    | `cargo run -p kisa-webview --example message_checks`    |
| See every shared control                    | `cargo run -p kisa-kit --example gallery`               |

Demo mode has a temporary profile and mail servers in memory. It never opens a real profile, the
keychain or the network's mail servers. Prefer it for trying anything out.

On Linux, build `kisa-message-view` first and after changing it; without it messages stay empty.
`scripts/linux-packages.sh` installs what the build needs on Ubuntu and Debian.

## What differs between systems

|                     | macOS                    | Windows                                | Linux                                    |
| ------------------- | ------------------------ | -------------------------------------- | ---------------------------------------- |
| Messages            | WebKit, in the window    | WebView2, in the window                | WebKitGTK, in the program `kisa-message-view` |
| Title bar           | The app's                | The app's                              | The desktop's, above the app's strip     |
| Own secrets         | Keychain                 | Credential Manager                     | Secret Service                           |
| Installed from      | Disk image               | Setup file, for one user               | AppImage                                 |
| Who made an update  | Checked: Kisa's team     | Not checked: there is no certificate   | Not checked                              |

- **Rune cannot host another window under its own on Linux.** `kisa-message-view` therefore draws each
  message out of sight and hands over pictures, and `kisa-webview` passes it clicks, keys and
  scrolling. It is a program of its own because GTK and Rune each want the main thread. WebKit's own
  sandbox needs `bwrap` and user namespaces. Where a system forbids those, as Ubuntu 24.04 does by
  default, the program shuts itself in with Landlock instead: the kernel lets it, and all it starts,
  read the system's files and fonts and none of the reader's. A page's scripts and requests are blocked
  either way; this is for one that finds a flaw in WebKit. Without either, as on kernels before 5.13,
  messages are still shown.
- **WebKitGTK is the system's.** The AppImage does not carry it, so it gets the system's security updates.
- **Line endings matter on Windows.** The hash of a migration is recorded, so `.gitattributes` keeps
  every text file as it is.

## The Electron app's mailbox

A release build opens the mailbox the Electron app left when there is one with its key: the folder
`kisa` in `~/Library/Application Support`, `%APPDATA%` or `~/.config`. That is how everyone who had Kisa before keeps their mail. **It is the user's real mail:
start a release build without `--demo` only when they ask for it.** Development builds never look
there. Without that mailbox, and always in development, the app has its own, in the folder of its
bundle id (`com.kisa.app`, `com.kisa.app.dev`).

- **Shared:** the database with its accounts, sign-ins, drafts, templates and scheduled mail, the
  files kept for drafts, and `app-settings.json`.
- **Taken over once:** at the first start `kisa-electron` copies the theme, shortcuts, sidebar and
  unread filter out of the browser's local storage, and the places of the windows, to this app's own
  folder. After that each app has its own.
- **Secrets** are read and written as Electron's `safeStorage` does (`ElectronSealer`), with the key
  in the Keychain item `kisa Safe Storage`, account `kisa Key`; on Windows with the key in that
  folder's `Local State`, which Windows protects for the user; on Linux with the key in the Secret
  Service or KWallet. macOS asks the user before it lets an
  app with another signature or bundle id read it. That format does not bind a sign-in to its account, as this app's own does.
- **One app at a time.** `kisa-electron` takes the lock that keeps two copies of the Electron app
  apart. While this app runs, starting the other one brings this one forward; while the other runs,
  this one says so and offers to try again. Two apps on one mailbox could send a message twice.
- **Before the first time** the database and its key are copied to `kisa-before-sharing` in this
  app's own folder. To save the space, empty that folder but leave it: a missing one is made again.
- **Migrations may only add.** Going back to 0.2.4 must stay possible, so that app has to go on
  working with the database. The migrations are in `crates/kisa-db/migrations`; list a new one in
  `migrate.rs`.

If the Electron app is first used after this one, this one changes over to that app's mailbox at its
next start. Its own stays on disk.

## Packaging

```bash
scripts/package.sh
```

It installs Rune's packager the first time, gathers the licences the app carries, and writes
`target/bundle/Kisa.app` as `rune.toml` says. On Windows it makes `Kisa-windows-x86_64-setup.exe`, run
from Git's shell, and on Linux an AppImage, for which it needs `appimagetool`.

On macOS, unless told who signs it, the app is only signed for this
Mac. With a Developer ID certificate in the keychain, set
`APPLE_SIGN_IDENTITY="Developer ID Application"`: macOS then knows the next build as the same app, and
keeps what the user allowed it, such as the keychain. Before a
signed release, run `cargo test -p kisa-secrets --test system_key_store -- --ignored`, which uses the
real keychain.

Outlook accounts need Kisa's Microsoft client ID, `MAIN_VITE_MICROSOFT_CLIENT_ID`. Every build takes
it from the environment or else from `.env.local` in this folder. After adding
that file to a checkout that was built without it, `touch crates/kisa-app/build.rs`. Sign-ins in a
shared mailbox only go on working with the ID they were made with.

## Updates and releases

`kisa-updates` decides when to look for an update, and that only the user starts a download or an
install. Its `released` module does the work with Rune's `rune-update`. A new app is installed only if
it has the size and checksum the feed gives, and says that it is the version it should be. On macOS
it must also be signed by Kisa's team and notarized; elsewhere nothing is signed, and the feed's
HTTPS address is all that says whose it is. It is prepared
beside the one in use. After Kisa has quit in its usual way, the two change places in one step.

- **A failure is told to whoever asked.** A check, download or install the user started says so when
  it fails, and can be tried again. The regular checks fail without a word.
- **A version that does not start is taken back.** If the new app does not get as far as a window, the
  old one is put back and opened, and that build is not offered again. This undoes the app, not the
  mailbox: migrations may only add, for this too.
- **`main` first asks `run_errand` what a launch is for.** An update runs the new version while the old
  one still has the mailbox open: with `--stage-warm` or `--version` after the download, and with
  `--apply-update` to take its place. The setup file on Windows is the app too. None of these may
  reach `start::run`.
- **Update feeds.** The release workflow sets `KISA_UPDATE_FEED` at build time.
  Release builds skip updates in demo mode and when built without a feed. A signed
  development bundle can read the address at launch, including in demo mode, and
  test updates without notarization.

  ```bash
  scripts/package.sh --debug --id com.kisa.app.dev --format app,app-zip --sign-identity "Developer ID Application" -o /tmp/kisa-new
  ```

  ```bash
  bun scripts/release-feed.ts /tmp/kisa-new/release http://127.0.0.1:8765 /tmp/kisa-new
  ```

  Do that for a higher `version` in `Cargo.toml`, serve its `release` folder on that port, and start an
  older bundle's `Contents/MacOS/Kisa --demo` with `KISA_UPDATE_FEED=http://127.0.0.1:8765/latest.json`.

`bun run release` at the repository's root sets the version, commits and tags it. The tag `v<version>`
makes `.github/workflows/release.yml` build it on each system, sign and notarize it for
macOS, and publish it once all are there, with the secrets in
[`docs/releasing/macos-signing.md`](../docs/releasing/macos-signing.md).

- **Installed copies read the feed from the latest release**, so every release marked as the latest must
  have `latest.json`. To withdraw a version, release a newer one: copies never go back to a lower one.
- **The Electron app updates into this one.** It reads `latest-mac.yml` from the latest release, and
  installs `Kisa-mac-arm64.zip` only if it has the same bundle id and signer. It also names the app
  after its executable, which therefore has to be `Kisa`. Keep these for as long as anyone may still
  have 0.2.4. On Linux it reads `latest-linux.yml` and puts the new AppImage in the place of its own.
  On Windows it reads `latest.yml` and runs `Kisa-windows-setup.exe` with the words its own installer
  took. `released/windows.rs` understands those, installs into the old app's folder, and removes what
  that installer left in the registry.
- **Planned transition after 0.3.1.** The [feed script](scripts/release-feed.ts) still generates
  Electron feeds for each build. Before removing code marked "Delete after 0.3.1", point
  those three feeds at the 0.3.1 artifacts using `../v0.3.1/` and continue publishing the
  feeds with every release. That version can then update through `latest.json`.

## The crates

| Layer      | Crates                                                                                           |
| ---------- | ------------------------------------------------------------------------------------------------ |
| Rules      | `kisa-contracts` (what the interface may ask for), `kisa-mail`, `kisa-shared`, `kisa-text`       |
| Storage    | `kisa-db`, `kisa-store`, `kisa-secrets`, `kisa-settings`, `kisa-import`, `kisa-electron`, `kisa-files` |
| Network    | `kisa-net`, `kisa-imap`, `kisa-smtp`, `kisa-accounts`                                            |
| Work       | `kisa-engine`, `kisa-send`, `kisa-ai`, `kisa-updates`, put together by `kisa-services`           |
| Interface  | `kisa-kit` (look, motion, controls), `kisa-html`, `kisa-webview`, `kisa-composer`, `kisa-ui`     |
| Systems    | `kisa-windows` (calls to Windows), `kisa-message-view` (the program that draws messages on Linux) |
| App        | `kisa-app`; `kisa-demo` for demo mode; `kisa-fake` for drawing screens in tests                  |

`kisa-ui` knows only `kisa-contracts`, so every screen runs without an engine. Read
[`crates/kisa-kit/README.md`](crates/kisa-kit/README.md) before drawing anything and
[`crates/kisa-ui/README.md`](crates/kisa-ui/README.md) before touching a screen.

## What must hold

- **Never retry an uncertain send automatically.** `kisa-smtp` knows whether the server had agreed to take a message
  when a connection broke. After that point nothing sends it again without asking. Every message
  is marked as being sent, on the disk itself (`Db::write_durably`), before it is handed over.
- **What the user did is saved before a server is asked.** Changes to mail and messages to send are on disk first, and
  leave it only once the server has them or has refused them. Quitting, a crash or a lost connection only puts them off.
- **A message stays inside its page.** Its scripts are off, and every request is blocked until the user
  allows images, and then all but `https:` images: by a WebKit rule list, and on Windows by a handler
  that answers each request of the page. It navigates nowhere; pressed web links
  are reported and opened by the system's browser.
- **Secrets stay sealed.** Passwords and refresh tokens are stored encrypted with a key from the
  system's credential store, bound to their account, except in a mailbox shared with the Electron app. Access tokens live in memory only.
- **Mail work stays off the interface's thread**, and foreground work goes before background work.

The interface and the engine share one process, with no sandbox between them. The web view's own
process is the boundary that hostile content meets.

## Rune

Rune is pinned to one revision in `Cargo.toml`. Look again at these when moving it:

- **A place for pages on Windows.** Rune has one only in a window that the GPU draws from the start,
  into visuals of Rune's own. `kisa-webview` asks for that with `RUNE_CPU_FIRST`, `RUNE_RESIZE_SYNC`
  and `WGPU_DX12_PRESENTATION_SYSTEM`, or messages would stay blank. While a window is solid, Rune
  also leaves out pages in a scrolling area, so the message view keeps an empty
  `paint_contained_self` box beside the page. Windows keeps an older picture of the window under all
  of this, so whatever the page has not drawn yet is covered with the colour behind the message.
- `[profile.dev.package.rune-runtime-a11y]` turns off a check that stops debug builds.
- `selection_for` in `kisa-kit/src/theme.rs`: Rune always gives the system scheme's selection colour.
- `name_plus_key` in `kisa-app/src/menu.rs`: Rune names menu keys by their place on a US keyboard.
- `cargo run -p kisa-kit --example motion_report` measures the numbers in `kisa-kit/README.md`.

A debug build takes `--inspect-socket PATH`, through which its windows can be read, driven and
photographed. Use it with `--demo` only.
