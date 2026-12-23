# Architecture

How Kisa is built is in [`apps/rune/README.md`](../../apps/rune/README.md): its crates, what must hold, and how it is run, packaged and released. [`kisa-kit`](../../apps/rune/crates/kisa-kit/README.md) describes how it looks and moves, and [`kisa-ui`](../../apps/rune/crates/kisa-ui/README.md) how screens are made.

The documents here say how Kisa behaves, feature by feature, and why. Up to 0.2.4 Kisa was an Electron app, and most of them were written for it. The Rust app was made to behave the same, so the behavior in them still holds, but many still name that app's parts. Read them as follows, and correct a document when you change what it describes.

| Where a document says | It is now |
| --- | --- |
| renderer, React component, hook, store | `kisa-ui`, which knows only `kisa-contracts` |
| ui-sdk, primitives, Motion, CSS | `kisa-kit` |
| preload, `desktopBridge`, IPC, Effect Schema codecs | the `KisaService` trait and types of `kisa-contracts`. It is one process, so nothing is encoded |
| main | `kisa-services`, and the crates it puts together |
| `packages/mail` | `kisa-mail`; its loops and sessions are in `kisa-engine` |
| imapflow, nodemailer | `kisa-imap`, `kisa-smtp` |
| the database utility process, `packages/database`, Drizzle | `kisa-db`, with its own threads and `migrations`, and `kisa-store` |
| `safeStorage` | `kisa-secrets` |
| the sandboxed message `iframe` | `kisa-html` makes the document, `kisa-webview` shows it in a `WKWebView` |
| Tiptap, ProseMirror | `kisa-composer` |
| Effect fibers, scopes, semaphores | Tokio tasks |
| Windows, Linux | supported; [`apps/rune/README.md`](../../apps/rune/README.md) says what differs there |

The [Electron app's own design](../research/2026-12-23-electron-app/desktop.md) and [its interface](../research/2026-12-23-electron-app/ui.md) are kept as history. Its code is in the repository's history up to `eefa09d2`.
