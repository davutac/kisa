# Rune cookbook: host side, native views, headless testing, Cargo

Scope: everything outside view code that Kisa needs from Rune at rev `d6b9a6262ee1b30900a6e5128bb5462831204e89`.

- Paths without a prefix are in the Rune checkout (`/private/tmp/claude-501/s/128070062104/scratchpad/rune-src`). `K:` paths are in this worktree under `apps/desktop/src/`.
- "Verified" means seen running. Everything else is read from source. Code blocks marked _composed_ are assembled from cited signatures and have not been compiled.
- Only macOS is covered in depth. Rune's own Electron mapping table is `ELECTRON.md:49-78`; the best worked example is `examples/electron-port/src/` (`main.rs`, `desktop.rs`, `persistence.rs`, `state.rs`, `tests.rs`).

## 1. Decisions

1. One `App<Kisa>` with one state struct; every other window is a `SharedWindowSpec<Kisa>`. Per-window state is a map in the struct, keyed by window key.
2. Engine threads never touch state. They call `AppHandle::update`.
3. Mail bodies are `WKWebView`s hosted with `El::native_view_under`, sized to their content height, with a subclass that forwards `scrollWheel:` to the window's content view. This works without forking Rune (section 14.6: verified with synthetic events, not yet with a trackpad).
4. Quit always goes through `request_quit`, never `quit`.
5. Notifications and login items need a signed `.app`; develop them in a bundle with a stable signing identity.
6. All `unsafe`/Objective-C lives in one crate.
7. Do not use Rune's HTML printing for mail, or `rune-http` alone for HTTPS.
8. Pin the rev. Wrap host calls in one module so an API change touches one place.

## 2. App and AppSpec

`AppSpec<S>` (`crates/rune-host/src/app/spec.rs:9-51`): `title`, `size`, `min_size: Option<(f32,f32)>` (`None` means 420x400), `init: fn() -> S`, `view: fn(&S, &mut Cx<S>) -> El`, `scenes: &'static [(&'static str, fn(&mut S))]`, `fonts`, `families`, `setup: Option<fn(&mut S, Waker)>`, `poll: Option<fn(&mut S, f64, &mut Tx) -> bool>`, `on_key: Option<fn(&mut S, &KeyEvent, &mut Tx) -> bool>`. End literals in `..AppSpec::new(..)` (`AGENTS.md:42`).

Hooks are plain `fn` pointers, so they cannot capture. Anything a hook needs must live in `S`. The exceptions that take closures are `App::init`, `on_window`, `on_ready`, `on_open_args` and `on_panic`.

| Need | API | Where |
| --- | --- | --- |
| Handle before `run` | `App::handle()` | `crates/rune-host/src/app.rs:709` |
| State from a closure | `App::init(FnOnce() -> S)` | `crates/rune-host/src/app/run.rs:156` |
| Load state off the UI thread | `App::init_send(prewarm, finish)` | `app/run.rs:172` |
| Start; exits 1 on start failure | `App::run()`, `App::try_run()` | `app/run.rs:292`, `:313` |
| Survive window close | `App::keep_running()` | `app/run.rs:251` |
| Free the GPU in the tray | `App::release_gpu_when_closed()` | `app/run.rs:259` |
| After frame 1 | `App::on_ready(FnMut(&WindowHandle))` | `app/hooks.rs:671` |
| Focus | `App::on_focus` | `app/hooks.rs:46` |
| Sleep, wake, lock | `App::on_power` | `app/hooks.rs:333` |
| Network change | `App::on_network_change` | `app/hooks.rs:105` |
| Panics | `App::recover_panics()`, `App::on_panic` | `app/hooks.rs:40`, `:512` |

Startup order, following `examples/electron-port/src/main.rs:60-166`. _Composed_:

```rust
fn main() {
    rune::prewarm_gpu();                       // crates/rune-host/src/render/device/policy.rs:25
    let headless = rune::is_headless();        // crates/rune-host/src/app/app_args.rs:144
    rune::set_app_id("com.kisa.app");          // app/app_args.rs:111
    if !headless && !rune::single_instance("com.kisa.app") { return; }

    let app = App::new(AppSpec { min_size: Some((860.0, 560.0)), scenes: SCENES,
            ..AppSpec::new("Kisa", (900.0, 670.0), Kisa::fixture, view::root) })
        .titlebar(Titlebar::new(42.0).traffic_lights(18.0, 14.0))
        .macos_window(MacWindowOptions::default().accepts_first_mouse(false))
        .keep_running()
        .on_placement(host::on_placement)
        .on_close_request(host::on_close_request)
        .on_quit_request_with_reason(host::on_quit_request)
        .on_quit_cleanup(Duration::from_secs(5), host::on_quit_cleanup)
        .on_reopen(host::on_reopen);
    let handle = app.handle();
    if !headless { host::install_notification_clicks(handle.clone()); } // before run, main thread
    app.init(move || Kisa::load(handle.clone(), headless))
        .on_ready(move |_| host::after_first_frame())  // tray, engine start, login-item status
        .run();
}
```

`fixture` must return demo data only, because the headless tools use it. In headless runs use `Prefs::memory()`, `Credentials::memory()` and no engine.

## 3. State, threads, poll

`AppHandle<S>` is `Clone + Send` (`crates/rune-host/src/app/handle.rs`):

- `update(FnOnce(&mut S, &mut Tx) + Send + 'static)` `:260`. Runs on the UI thread, in order, also with no window open.
- `update_if(..-> bool)` `:272` redraws only when it returns true. Use it for sync progress that usually changes nothing visible.
- `wake` `:39`, `open` `:46`, `show` `:51`, `hide` `:55` (no close callback), `close` `:101`, `set_dock_icon` `:160`, `is_visible` `:192`, `open_shared_window` `:339`.

Off-thread helpers (`crates/rune-core/src/task.rs`): `spawn(name, work) -> io::Result<()>` `:173`, `spawn_background` `:193`, `spawn_after(name, delay, work)` `:211`, `serve(name, rx, each)` `:231` (a thread that drains a channel). `Latest` (`crates/rune-core/src/latest.rs:471`) with `request` `:541` and `debounce` keeps only the newest answer: use it for search.

Pattern: the engine owns its threads and connections, reads commands from a channel and reports through `update_if`. Batch events per account and send one update, because any change to `S` marks every window that shares `S` dirty (`crates/rune-host/src/window/spec/shared.rs:13-15`).

`poll` runs at the start of every frame, not on a timer, and gets virtual time in headless runs (`app/spec.rs:9-51`). Do not use it to wait for work: an idle window draws no frames (`ELECTRON.md:104`). Use `update` or `spawn_after`.

`Prefs` (`crates/rune-core/src/prefs.rs:111`): `open(app_id)`, `at(path)`, `memory()`, `get`, `set`, `remove`; one JSON file, rewritten atomically. Good for window placement and small settings, not mail.

## 4. Windows

### 4.1 Shared windows

`SharedWindowSpec::new(key, title, size, view)` (`window/spec/shared.rs:167`, under `crates/rune-host/src/`). Open with `Tx::open_shared_window(spec)` (`crates/rune-el/src/el/tx/window.rs:793`) or `AppHandle::open_shared_window`. In the view and handlers, `Cx::window_key()` (`crates/rune-el/src/runtime/cx/window.rs:114`) and `Tx::window_key()` (`el/tx/window.rs:692`) say which window is asking.

- Closing drops only that window and its key can be reopened (`shared.rs:17-20`). With `keep_running` on the spec, close hides it; it never keeps the app alive on its own (`shared.rs:334-336`).
- Focus an open one with `Tx::focus_window(key)` (`el/tx/window.rs:70`).
- Remove its entry from the state map in the spec's `on_close`.

| Window | Key | Default / minimum | Source |
| --- | --- | --- | --- |
| Main | `main` (Rune's default, `app/options/window_policy.rs:264`) | 900x670 / 860x560 | `K:main/window/window-state.ts:10-13,27-30` |
| Conversation | `thread\0{accountId}\0{threadId}` | 760x720 / 520x420, title "Conversation — Kisa" | `K:main/window/create-window.ts:24-29,148-212` |
| Attachment preview | `attachment\0{accountId}\0{messageId}\0{part}` | 920x760 / 520x420, title is the file name | `K:main/window/window-state.ts:32-48`, `K:main/mail/attachment-actions.ts:195-240` |

The account must stay in the key: two accounts may share thread ids.

### 4.2 Add account sheet: missing

Kisa shows Add account as a macOS sheet, offset 42 below the title bar, not resizable (`K:main/auth/account-setup-window.ts:168-197`). Rune has no sheet or parent-window API on macOS: transient and modal windows are "Ignored on other platforms" (`window/spec/transient.rs:7-20`).

Proposal: draw the sheet inside the main window as an `El::modal` panel that slides from below the 42 pt band, with the background inert. The app password then stays in one text field of one window. Calling `beginSheet:` through `WindowHandle::with_raw_handle` (`window/handle/requests.rs:506`) is possible but Rune does not know about it; try it only if the drawn sheet is not close enough.

### 4.3 Options

- `WindowOptions` (`window/spec/options.rs:67-111`): `resizable`, `transparent`, `borderless`, `always_on_top`, `visible`, `max_size`, and others.
- `MacWindowOptions` (`options.rs:402`). `accepts_first_mouse` (`:457`) defaults to true in Rune and false in Electron. Set it to `false`, or a click that activates the window also selects a thread.
- Runtime: `Tx::set_title` `:152`, `minimize` `:95`, `toggle_maximized` `:103`, `set_full_screen` `:137`, `close_window` `:76`, `resize_window` `:539` (all `crates/rune-el/src/el/tx/window.rs`).
- Kisa's window background is `#121212` and the window is shown when ready (`K:main/window/browser-window.ts:36-64`). Rune presents its own first frame, so make frame 1 the real shell with the same background, not a splash.

### 4.4 Title bar and drag regions

`Titlebar` (`crates/rune-el/src/window/titlebar.rs`): `new(height)` `:43`, `traffic_lights(x, y)` `:50`, which is the close button's top-left in points and documented as Electron's `trafficLightPosition`.

Kisa: height 42, x 18, y `round((42 - 14) / 2) = 14` (`K:shared/window-chrome.ts:1-6`), so `Titlebar::new(42.0).traffic_lights(18.0, 14.0)`. Set the same on every shared window.

- The content is full size and only elements with `.window_drag()` drag (`titlebar.rs:8-10`). A double click there zooms or minimises as the system setting says; `window_drag_only` does not (`docs/api-index.md:1235-1236`).
- Space for the lights: `Cx::chrome_insets()` (`crates/rune-el/src/runtime/cx/window.rs:338`) gives `ChromeInsets { leading, trailing, height, top }` (`titlebar.rs:163-185`). Use `leading` instead of a constant: in full screen the lights are gone. Also `Cx::is_full_screen` `:494`, `Cx::full_screen_top_inset` `:350`.

### 4.5 Placement

- `App::on_placement(fn(&mut S, WindowPlacement, &mut Tx) -> bool)` (`crates/rune-host/src/window/placement.rs:152`), also on `SharedWindowSpec` (`shared.rs:418`). Coalesced, not called headless. Return `false`: nothing to redraw.
- Restore with `App::window_placement(saved)` (`placement.rs:246`) or `SharedWindowSpec::window_placement` (`shared.rs:449`). It drops an off-screen position and keeps the size.
- `WindowPlacement` (`window/spec/display.rs:258`) is in physical pixels, is `Copy`, and has no serde. Write your own record; copy `examples/electron-port/src/persistence.rs`.
- On macOS `restore` is `None`, so there is no equivalent of Electron's `getNormalBounds()`. Keep the last placement that was not maximized, minimized or full screen in state and save that one. Kisa's rules are `K:main/window/window-state.ts:112-128,235-254`; one of them, at least 100 visible px on a display, is not Rune's rule, so check it before passing the placement if it must match.

## 5. Hide, Dock icon, reopen, quit

Kisa hides the main window on close when `runInBackground` is on (`K:main/window/create-window.ts:127-136`), removes the Dock icon when no window is visible, puts it back on show, and checks again after 1.1 s (`K:main/window/window-visibility.ts:8-57`, `K:main/app/background-visibility.ts:22-48`).

- `keep_running()` makes close hide. `on_close_request(fn(&mut S, &mut Tx) -> CloseResponse)` (`app/hooks.rs:245`) returns `Close` or `Defer`. When `runInBackground` is off, call `tx.request_quit()` from it.
- `AppHandle::set_dock_icon(bool)` (`app/handle.rs:160`) switches between regular and accessory. Call it from one function that counts visible windows, after every open, hide and close.
- `on_reopen(fn(&mut S, bool, &mut Tx) -> bool)` (`app/hooks.rs:290`): Dock click or a second `open`. Return false for Rune's default, which shows the last hidden window. In an accessory app the default brings nothing back (`app/hooks.rs:283-284`), so when the Dock icon is hidden handle it: `set_dock_icon(true)`, then `open()`, and return true.

Quit (`crates/rune-host/src/app/quit_request.rs`):

- `on_quit_request_with_reason(fn(&mut S, QuitReason, &mut Tx) -> QuitResponse)` `:128`. Return `Quit` for `SessionEnd`; `Defer` while a draft is unsaved or a send is in flight, then continue later.
- `on_quit_cleanup(Duration, fn(&mut S, QuitCleanup, &mut Tx))` `:202`. Stop engine threads and close SQLite here, then `cleanup.finish()`. Skipped on `SessionEnd`, so the store must also survive a hard stop. Order: `on_close`, `on_quit`, `on_quit_cleanup`.
- `Tx::quit` (`crates/rune-el/src/el/tx/quit.rs:22`) and `AppHandle::quit` (`app/handle.rs:119`) skip the quit request. Use `request_quit` (`tx/quit.rs:43`, `app/handle.rs:130`). The example's tray calls `handle.quit()` (`examples/electron-port/src/desktop.rs:438`); do not copy that.

## 6. Tray

`crates/rune-shell/src/tray.rs`: `TraySpec::new(id, title, icon)` `:189`, `.tooltip`, `.menu(Vec<TrayItem>)`, `.menu_on_primary_click(bool)` `:212`. `Tray::new(spec, impl Fn(TrayEvent) + Send + Sync + 'static) -> Result<Tray, TrayError>` (`tray/handle.rs:10`) runs on the main thread. Keep the value alive: dropping it removes the icon.

`TrayIcon::from_png` (`tray/icon.rs:162`), `with_representation` `:261` for @2x, `point_size` `:289`, `template(true)` `:307`. `TrayItem::action(id, label)` (`tray/item.rs:7`).

Kisa (`K:main/window/tray.ts:25-47`): 14 pt high template icon, tooltip "Kisa", items "Open Kisa" and "Quit". Electron opens a context menu on a primary click, so set `menu_on_primary_click(true)`; then no `Activate` arrives. Create it in `on_ready` (`ELECTRON.md:102`).

## 7. Menus

`MenuItem<S>` (`crates/rune-host/src/app/menu/items.rs`): `new(title, fn(&mut S, &mut Tx))` `:168`, `submenu` `:223`, `about` `:247`, `separator` `:254`, `id` `:257`, `menu(title)` `:261`, `after(anchor)` `:267`, `key_equivalent(Shortcut)` `:268`, `enabled` `:296`, `checked` `:297`. Parse with `"mod+n".parse::<Shortcut>()`. Install with `App::menu_item` (`app/menu.rs:17`) and change with `AppHandle::set_menu` (`app/menu.rs:56`).

Feature `macos-standard-menus` (on by default) installs Edit (undo, redo, cut, copy, paste, select all) and Window (minimize, zoom, close, bring to front); the Application menu with Quit, Hide, About and Services is the window layer's default (`crates/rune/Cargo.toml:228-237`). These actions go to the first responder, so Copy works in a focused web view.

Kisa's menu (`K:main/app/application-menu.ts`) is App, File, Edit, View, Window. Add View yourself: Actual Size, Zoom In, Zoom Out, Toggle Full Screen (`tx.set_full_screen`). Kisa leaves Reload out on purpose because it collides with the reply shortcuts. Zoom has no menu role; apply a stored factor with `Cx::zoom(k)` (`crates/rune-el/src/runtime/cx.rs:633`) in every view and give web views the same factor with `setPageZoom:`. Set it on every run of the view; a run that does not is unzoomed. Its docs describe it as Electron's `setZoomFactor`, with the same pixel snapping as Chromium.

Context menus: `El::on_secondary_press`, then `Tx::popup_menu(PopupMenu, anchor, on_pick)` (`crates/rune-el/src/popup_menu/mod.rs:98`), `PopupItem::new(id, title)` (`popup_menu/menu.rs:24`). Kisa's native menu is only for text: the ten editing items on fields, Copy and Select All on selected text, nothing elsewhere (`K:main/window/native-context-menu.ts`). Shape the field menu with `El::field_menu(build, on_pick)` (`docs/api-index.md:257`); `App::on_field_menu` is not called on macOS, where the native menu is used. In the web view override `willOpenMenu:withEvent:` and remove everything except Copy and Select All.

## 8. Notifications

Crate `rune-notify` (`crates/rune-notify/src/lib.rs`): `available()` `:194`, `post(&Notification) -> bool` `:234`, `remove(&[&str])` `:273`, `delivered(cb)` `:307`, `remove_group(&str)` `:340`, `on_click(impl Fn(Click) + Send + Sync + 'static)` `:441`; `permission(cb)` and `request_permission(cb)` in `permission.rs:107,148`. macOS needs a bundled app with an id (`lib.rs:9-20`).

Install `on_click` on the main thread before `App::run`. Early clicks are not buffered on macOS, so a click that launches Kisa is lost if it is installed late. The callback runs on another thread: go through `handle.update`.

`Notification` (`model.rs:105-211`): `new(id, title)`, `body`, `info(k, v)`, `action(id, label)`, `reply`, `sound(bool)` (silent by default), `group`, `avatar`, `image`. `Click`: `get(key)`, `action() -> Option<&str>` (`None` means the body was clicked). Actions do not bring the app forward (`mac.rs:323`), which suits Mark as read and Trash; for Open, show and activate the window yourself. In the foreground Rune still shows the banner (`mac.rs:444-463`); check `app_focused()` `:577` first if Kisa would not.

Kisa's shape (`K:main/mail/new-mail-notifications.ts:329,362-420`):

```rust
// composed
let mut n = Notification::new(format!("{account_id}:{message_id}"), title)
    .body(format!("{subtitle}\n{snippet}")).group(account_id).sound(sound)
    .info("account", account_id).info("thread", thread_id).info("message", message_id)
    .action("open", "Open").action("read", "Mark as read").action("trash", "Trash");
```

Missing: subtitle, group title, close and failure callbacks. Put the subtitle on the first body line. For Kisa's cap on active notifications keep your own ordered id list and reconcile it with `delivered`. Notification text is mail content: never log it.

## 9. Badge, progress, login item

- Badge: `rune::taskbar::set_app_badge(Option<u32>) -> Result<(), AppBadgeError>` (`crates/rune-shell/src/taskbar.rs:148`, re-exported by `crates/rune/src/taskbar.rs:5`). It returns `NoApplication` before the event loop starts. Replaces `K:main/app/unread-badge.ts:61`.
- Dock progress: `TaskbarProgress` does nothing on macOS (`ELECTRON.md:62`). Kisa shows indexing this way (`K:main/app/native-mail-index-progress.ts:12-22`). Same behavior needs a small `NSDockTile` content view in the Objective-C crate. That view must also draw the app icon; check that the badge still shows.
- Login item (`crates/rune-shell/src/login_item.rs`): `login_item_status()` `:322`, `set_login_item(bool) -> Result<LoginItemStatus, LoginItemError>` `:327`, `open_settings` `:314`. Uses `SMAppService`, needs a signed bundle, call off the UI thread. Handle the status that asks for approval in System Settings. `RUNE_LOGIN_ITEM=memory` for tests (`:60`).

## 10. Credentials

`rune::credentials::Credentials` (`crates/rune-shell/src/credentials.rs`): `system()` `:159`, `memory()` `:166`, `write_account(&self, service: &str, account: &str, secret: &[u8]) -> Result<(), CredentialError>` `:230`, `read_account` `:253` (`Result<Option<Credential>, _>`), `delete_account` `:271` (`Result<bool, _>`). Do not mix these with the service-only calls. They block, so use a worker thread. `Credential` hides itself in `Debug` and is zeroed on drop (`:46-48`). Headless runs use the in-memory store.

Suggested keys: service `com.kisa.app.app-password` or `com.kisa.app.microsoft-refresh-token`, account = Kisa's account id.

- Rune's own docs say the macOS backend has had no live calls to a real Keychain (`credentials.rs:50-53`). Write, read, overwrite and delete a dummy secret in a signed bundle before building on it. Fallback: a thin `SecItem` wrapper behind the same trait.
- Electron `safeStorage` blobs are encrypted under Chromium's own keychain item. This API cannot read them, so users sign in again unless the storage spec defines an import.
- Inference: a rebuild with a changing ad-hoc signature makes macOS ask again for keychain access. Use a stable development identity.

## 11. Files, clipboard, drag, links, print

**Dialogs** need feature `native-file-dialog`. `FileDialogOptions` (`crates/rune-el/src/file_dialog.rs:15`) has `title`, `directory`, `file_name`, `filters`, `.filter(name, &[ext])` `:98`. `Tx::open_file` `:34`, `open_files` `:132`, `save_file` `:151`, `open_folder` `:196` (`file_dialog/tx.rs`). Results are `Result<Option<PathBuf>, FileDialogError>`; `None` is cancel (`file_dialog/choice.rs:174`). Used for attachments, the recovery key and database import (`K:main/mail/attachment-actions.ts:125`, `K:main/database-recovery-key.ts:91`, `K:main/database-import.ts:435`). Tests: `FileDialogs::scripted` (`crates/rune-shell/src/file_dialog.rs:119`) or the `file-dialog` script step. Alerts: `MessageDialog` (`crates/rune-shell/src/message_dialog.rs:172`).

**Clipboard** (`crates/rune-el/src/clipboard/tx.rs`): `Tx::copy` `:166`, `copy_rich(ClipboardContent)` `:224`, `copy_image` `:303`, `copy_secret(text, clear_after)` `:358`, `read_clipboard(|s, &ClipboardContent, tx|)` `:477`. HTML: `ClipboardContent::new(text).with_html(html)` (`crates/rune-transfer/src/clipboard/content.rs:129-242`). Pasted HTML is untrusted; sanitize it in the composer. Kisa copies one-time codes as plain text (`K:main/mail/engine/copy-thread-code.ts:31`); `copy_secret` would add clearing, which is a behavior change.

**Drop in**: `El::on_drop_files(|s, &[PathBuf], tx|)` (`crates/rune-el/src/el/drop.rs:476`), `accepts_files` `:540`, `on_drop_hover(|s, bool, tx|)`. A web view that covers the target takes the drop itself; call `unregisterDraggedTypes` on the mail view.

**Drag out**: `El::drag_out(|s| Option<DragItem>)` (`crates/rune-el/src/el/handlers/press_drag.rs:252`), `on_drag_end` `:452`. For attachments not yet downloaded use `PromisedFile::new(name, FnOnce(&Path) -> io::Result<()> + Send)` (`crates/rune-transfer/src/drag_out/promise.rs:134`); the name is sanitized there. macOS cannot tell Escape from a refused drop: both are `Cancelled`. Kisa has no drag-out in main today, so this is optional.

**Links**: `Tx::open_url(&str) -> Result<(), OpenUrlError>` (`crates/rune-el/src/el/tx/window.rs:341`) takes http, https and mailto. Kisa allows only http and https (`K:main/electron/shell.ts:3`), so keep Kisa's check in front of it. Use `open_url_redacted` (`crates/rune-el/src/open_url.rs:142`) for the Microsoft sign-in page and links from mail, so the URL is not logged.

**Print**: Kisa's main and renderer have no print command, so nothing is needed for parity. If it is added, do not use `PrintSource::Html`: macOS parses it with `NSAttributedString` (`crates/rune-shell/src/print/macos.rs:235-250`), which is not WebKit, does not look like the message, and skips the remote-image rules. Use the web view's `printOperationWithPrintInfo:`, or `createPDF` with `PrintSource::Pdf` (`crates/rune-shell/src/print.rs:409-420`).

## 12. Single instance, URL schemes, HTTP, update

- `rune::single_instance(id) -> bool` (`crates/rune-shell/src/open_url/instance.rs:73`). On macOS it always returns true inside a bundle, since Launch Services handles that. Outside a bundle it uses a socket. Two copies of the bundle at different paths are therefore not stopped: keep a lock file next to the database as well.
- URL schemes: `rune::url_schemes` `:150`, `App::on_open_url` (`app/hooks.rs:395`), a `schemes` key in the bundle config. Kisa declares none, and Microsoft sign-in returns to a listener on `127.0.0.1`, so none are needed.
- `rune-http` (`crates/rune-http/src/client.rs:134-162`) is blocking HTTP/1.1 with no TLS and no redirects; you supply a `TlsConnector` through `with_tls`. The connector in `rune-update` is private. Share one rustls configuration with the mail engine: implement `TlsConnector` over it, or use another HTTP crate for OAuth, sender logos and AI.

**rune-update** defaults cover ed25519 and delta support; add `packaging`. Feeds: `GitHubReleasesFeed::rest_api(owner, repo)` (`crates/rune-update/src/feed/github.rs:57`), `StaticJsonFeed::new(url)` (`feed/static_json.rs:63`). `UpdaterService` (`service/mod.rs`): `start` `:92`, `snapshot` `:188`, `check` `:305`, `install` `:312`, `poll` `:409`, `set_auto_check_enabled` `:376`, `set_install_on_quit` `:380`. Match Kisa: no automatic download and no install on quit (`K:main/updates/updater.ts:101-102`). An update restart arrives as `QuitReason::Update`, so the draft check still runs.

Two risks. Rollout by a downstream app is not validated upstream (`ELECTRON.md:77`, issue #6142). And Electron installs use electron-updater, which expects its own feed format and a matching signature: give the Rune app its own feed, and treat moving existing users as a separate decision.

## 13. Bundle and signing

`rune bundle` reads `[package.metadata.rune.bundle]` or `rune.toml` `[bundle]` (`crates/rune-cli/src/bundle/config.rs:91-121`).

```toml
[package.metadata.rune.bundle]
name = "Kisa"
id = "com.kisa.app" # K: apps/desktop/electron-builder.yml:1
icon = "assets/icon.icns"
category = "public.app-category.productivity"
min_macos = "13.0" # Rune's default
formats = [
  "app",
  "app-zip",
  "dmg",
] # names: crates/rune-cli/src/bundle/mod.rs:186-200
```

- Signing: `APPLE_SIGN_IDENTITY`; notarization: `APPLE_NOTARY_PROFILE`, or `APPLE_NOTARY_KEY`, `_KEY_ID`, `_ISSUER_ID`. Without an identity the signature is ad hoc (`bundle/macos.rs:23`); with one it adds hardened runtime and a timestamp (`:252`). Secrets in the TOML are rejected.
- **The bundle id matters.** With `com.kisa.app` the new app shares notification permission, login item and Launch Services identity with the installed Electron app. Use `com.kisa.app.native` until release so both can run side by side, and give it its own data directory.
- Kisa's camera and microphone usage strings are Electron template leftovers. Do not carry them over.
- Local loop: `MAC_APP_SIGN="<identity>" scripts/mac-app --name "Kisa Dev" --id com.kisa.app.dev --exe kisa --bin target/debug/kisa` builds, signs and swaps the bundle in `~/Applications` and asks a running copy to quit (`scripts/mac-app.md`). It waits up to 15 s for Rune's ready receipt.

## 14. Hosting a WKWebView

### 14.1 API

`NativeView` (`crates/rune-shell/src/native_view/mod.rs`) is a slot, cheap to clone and not `Send`. `new()` `:210` on the main thread, `is_backed()` `:271`, `in_window()` `:282`, `set_occupied(bool)` `:293`, `has_subviews()` `:310`, `under_supported()` `:252` (true on macOS).

It implements `HasWindowHandle`; on macOS the handle is `RawWindowHandle::AppKit(h)` and `h.ns_view` is the container (`native_view/macos/backend.rs:212-224`). Add the web view as a subview: direct subviews are resized to the container (`macos/views.rs:75-89`).

```rust
pub fn native_view(self, view: &(impl AsHostedNativeView + ?Sized)) -> Self        // crates/rune-el/src/el/rare/native_view.rs:142
pub fn native_view_under(self, view: &(impl AsHostedNativeView + ?Sized)) -> Self  // :181
```

### 14.2 Above or under

|  | `native_view` (above) | `native_view_under` |
| --- | --- | --- |
| Rune content over it | Cut out of the native view with a mask; soft shadows and translucency over it are wrong | Drawn normally; Rune punches a transparent hole at the element's paint position |
| Behind a modal | Hidden | Visible, but inert |
| In a rotated, cached or group-isolated layer | Shown | **Hidden for those frames** |
| Source | `native_view/mod.rs:27-36` | `el/rare/native_view.rs:145-154`, `crates/rune-runtime-paint/src/runtime/paint/native_view.rs:247-258` |

Use `native_view_under` for mail: menus, tooltips and dialogs must cover the message. Verified in a spike by another reader (`/private/tmp/claude-501/s/128070062104/scratchpad/spike/`, `2-popover.png`): an opaque Rune popover drew over the web view.

### 14.3 Clip, opacity, animation

- `.radius(..)` on the hosting element clips the web view. Verified: 12 pt corners in `1-initial.png`.
- Element opacity becomes the view's alpha and at 0.001 or less it is not drawn (`native_view/macos/backend.rs:244-249`), so a fade works if it does not isolate the group.
- A scrolling ancestor clips the host and never resizes the web view.
- When a subtree is exiting, the native view disappears **at once** (`paint/native_view.rs:244-246`): exit animations lose the message body. For any exit or group effect take a `takeSnapshotWithConfiguration:` picture first, show it as a Rune image, animate that, and remove it after. Snapshots of mail stay in memory only.
- A scale transform probably resizes the hosted frame and makes the page reflow. This is an inference. Use the picture for scale too.
- The web view and Rune present in the same transaction, so they should not drift while scrolling. Confirm by eye.

### 14.4 Focus and keys

Tab moves into the page and out again through sentinel views (`native_view/macos/focus.rs:319-368`), and pressing Rune content takes focus back. Command shortcuts reach the web view only while it is first responder (`macos/views.rs:147-171`).

After a click in the message the web view is first responder and receives plain keys, so `j`, `k`, `e` would stop working. In the subclass override `keyDown:` and send every key to `self.window.contentView`, except keys that need the page: Tab, and Copy and Select All, which arrive as menu actions. Untested. If Rune drops keys because it is not first responder, the fallback is a call from `keyDown:` into the app's own hotkey table through `AppHandle::update`.

### 14.5 Mail body recipe

1. `WKWebViewConfiguration` with `WKWebsiteDataStore.nonPersistentDataStore` and `defaultWebpagePreferences.allowsContentJavaScript = false`. Verified: the page's script did not run, while the app's own `evaluateJavaScript` in `WKContentWorld.defaultClientWorld` did.
2. Compile a `WKContentRuleList` that blocks every remote load. Load the message only after it is installed, and use a second rule list when the user allows images. Keep Kisa's CSP and sanitizing as the first layer.
3. `loadHTMLString:baseURL:` with a nil base URL.
4. A navigation delegate that cancels everything except the first load and passes clicked http and https links to Kisa's check. A UI delegate that refuses new windows.
5. Measure `document.documentElement.scrollHeight` after load and on width changes, then set the element's height. Do not make the web view scroll vertically.
6. Bound the number of live web views (expanded messages near the viewport) and cap the height. WebKit runs helper processes, so memory is not one small process as `ELECTRON.md:88-104` suggests.
7. Handle `webViewWebContentProcessDidTerminate:` by loading the message again.

Item 2 matters most: Electron's session request filter has no direct equivalent, and a missing rule list is a privacy leak that no snapshot test shows.

### 14.6 Scrolling (issue anomalyco/rune#10178)

**Why it is swallowed.** The clip view's `hitTest:` returns the web view (`native_view/macos/views.rs:129-145`), AppKit sends it `scrollWheel:`, and WebKit consumes the event. Rune's view never sees it. Upstream plans `NativeView::set_passes_scroll(bool)`; the issue was open and marked needs-design on 2026-12-19, and the method is not in the pinned rev.

**Workaround without a fork.** Subclass and hand the event to the content view, which is Rune's view and implements `scrollWheel:`:

```rust
// compiled and run in the spike (src/main.rs)
define_class!(
    #[unsafe(super(WKWebView))]
    #[thread_kind = MainThreadOnly]
    #[name = "KisaSpikeWebView"]
    struct MailWebView;
    impl MailWebView {
        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, event: &NSEvent) {
            if let Some(v) = self.window().and_then(|w| w.contentView()) {
                unsafe { let _: () = msg_send![&*v, scrollWheel: event]; }
            }
        }
    }
);
match slot.window_handle().map(|h| h.as_raw()) {
    Ok(RawWindowHandle::AppKit(h)) => unsafe { h.ns_view.cast::<NSView>().as_ref().addSubview(&web) },
    other => eprintln!("no handle: {other:?}"),
}
```

It works because Rune reads only the event itself: position, deltas, precision and phases (`crates/rune-window/src/macos/view.rs:769-783`).

**Evidence.** Eight synthetic pixel events of -60 sent to the web view scrolled the Rune list; between `1-initial.png` and `4-scrolled.png` (16:22:48) the content moved about 480 pt. An earlier run did not scroll because its events had no position inside the window: Rune ignores wheel movement while it thinks the pointer has left (`crates/rune-host/src/window/host/events/window/pointer/gestures.rs:28-33`). Synthetic tests must therefore set a location over the window.

**Not verified:** a real trackpad with begin, end and momentum phases, rubber-banding, a mouse wheel, and whether every WebKit hit lands on the subclass and not on a private subview. Test these by hand first, before building the reader on it.

**Wide messages.** Decide the axis when a gesture begins: mostly horizontal and the page is wider than its frame goes to `super`, everything else goes to the content view. Keep the whole gesture, momentum included, on one target; otherwise Rune or WebKit sees a begin without an end.

Responder-chain forwarding (`nextResponder`) would pass Rune's container views first and depend on none of them overriding the method. Sending directly to `contentView` avoids that.

### 14.7 Bindings

Use `objc2` 0.6 with `objc2-web-kit` 0.3, `objc2-app-kit` 0.3 and `block2` 0.6: typed WebKit, and they built next to Rune in the spike. `rune-objc` has `msg_send!` and `ClassBuilder` (`crates/rune-objc/src/lib.rs:288`, `class_builder.rs:30-137`) but no WebKit types.

## 15. Headless testing

### 15.1 In `cargo test`

`App::headless_runtime(self, size: (f32, f32), env: Env) -> Runtime<S>` (`crates/rune-host/src/app/headless.rs:25`) keeps the app's hooks and skips `on_ready`; `headless_runtime_with_on_ready` `:62` runs it after frame 1. `Runtime::new(state, view, size, Env::new(dark, scale))` tests a view alone.

| Need | Method | Where |
| --- | --- | --- |
| Advance time | `frame(dt)`: seconds since the last frame, **not** absolute time | `crates/rune-runtime/src/runtime/api/frame.rs:51` |
| Run to rest | `settle_all()`, `animating()`, `settled()` | `api/frame.rs:263,313,326` |
| Wall clock | `set_wall_time(SystemTime)` | `api/settings.rs:726` |
| Find, click | `find(key) -> Option<(f32,f32)>`, `click(key)`, `click_by_role(role, name)` | `api/elements.rs:34,87,167` |
| Pointer | `pointer_move`, `pointer_down`, `pointer_up`, `wheel(x, y, dy)` | `input/api.rs:59,98,99,157` |
| Keys | `key(KeyEvent { key, mods })`, `ime`, `paste` | `input/api.rs:303`, `crates/rune-core/src/keys.rs:468` |
| Files | `drop_files(paths, at)` | `input/api/surfaces.rs:30` |
| State | `rt.state`, `update(\|s, tx\| ..)` | `api/update.rs:133` |
| Windows | `with_window(key, f)`, `shared_window_keys()`, `request_close_window(key)` | `api/host_ext.rs:446,412,470` |
| Lifecycle | `request_close()`, `request_quit(reason)`, `quit_cleanup_status()` | `api/host_ext.rs:628,673,602` |
| Accessibility | `accessibility_json()`, `accessibility_action(key, ..)` | `api/a11y.rs:137,18` |
| Web views | `native_views() -> &[NativeViewDraw]` | `api/scaled_paint.rs:101` |

`AppHandle::update` calls are applied at the next `frame`, so an engine test sends events, calls `frame(0.0)` and asserts.

For animation parity, step `frame(1.0 / 120.0)` and compare values at known times with the timings of the Electron app. `HeadlessStepper` (`app/headless_stepper/stepper.rs:127-317`) does this with real pixels: `step_frame`, `seek_to_time`, `read_rgba_buffer`.

### 15.2 From the command line

Debug builds have these flags; release builds need feature `tooling` (`crates/rune/README.md:425-455`). All flags: `crates/rune-host/src/app/flags.rs:125-480`.

```sh
B=target/debug/kisa
$B --list-scenes --json
$B --snap out.png --scene inbox --settle --size 900x670 --scale 2 --theme dark
$B --tree tree.json --scene inbox --settle          # layout, styles, animated values, a11y
$B --scene inbox --script open.json --frames 24 --every 2 --strip strip.png
$B --scene inbox --script open.json --video open.mp4 --fps 120 --until-idle 0.4 --max-duration 8
$B --scene inbox --script open.json --trace run.jsonl   # per-frame values, for scripts/motion-audit
$B --window "thread..." --list-windows
```

- Scenes are `AppSpec::scenes`: a name and `fn(&mut S)`. Make one per screen state: inbox, empty, loading, offline, thread open, composer, settings pages, each dialog. They are also the unit for comparing with Electron screenshots.
- Time is virtual and advances 1/fps per frame. `--at 0.12` is a point inside an animation; `--settle` is the end state. `--realtime` runs `on_ready` and uses the wall clock, so do not use it for comparisons.
- `--prefer`, `--text-scale` and `--crop KEY` cover reduced motion, large text and single components.
- Fix everything else that varies: a pinned clock for relative dates, sample mail, no network, Inter from `AppSpec::fonts`.

Script (`crates/rune-devtools/src/tooling/script.rs`), an array of timed steps:

```json
[
  { "t": 0.1, "type": "tap", "key": "thread-0" },
  { "t": 0.6, "type": "wheel", "key": "reader", "dy": -240, "precise": true },
  { "t": 1.0, "type": "key", "name": "k", "cmd": true },
  { "t": 1.2, "focus_key": "search" },
  { "t": 1.25, "type": "type", "text": "invoice", "every": 0.03 },
  { "t": 2.0, "quit_request": "user" }
]
```

Other steps: `move` `:295`, `drag` `:324`, `clipboard` `:441`, `paste` `:445`, `resize` `:474`, `menu-pick` `:485`, `file-dialog` `:490`, `mark` `:540`; fields `menu` `:96`, `close_request` `:124`, `prefer` `:169`, `drop_files` `:567`. `type` ignores `key`, so focus first. `"cmd": true` is the portable shortcut modifier.

### 15.3 Native views in snapshots

A web view **never appears** in a snapshot. The element lays out and reports its placement (`crates/rune-el/src/el/rare/native_view.rs:132-134`). With `native_view` it also draws its own fill. With `native_view_under` it does **not**: headless painting still punches the hole and drops the fill (`paint/native_view.rs:338`, `paint/build/primitives.rs:188-201`), so the body area is transparent in the PNG; only the border and children draw. This is read from source, not seen in a snapshot. So:

1. When `rune::is_headless()`, do not create a web view. Draw a stored picture of the sample message, or a plain filled block of the same height, as a **child** of the hosting element; a fill on the element itself would vanish.
2. Assert the geometry with `native_views()`: visible, clipped, and inert behind a modal.
3. Test the WebKit crate alone, in a small live program on macOS: no script, no remote request against a local test server, link routing, height, scroll forwarding. The spike shows the screenshot method (`CGWindowListCreateImage` on its own window).

## 16. Cargo

```toml
[workspace.dependencies]
rune = { git = "https://github.com/anomalyco/rune", rev = "d6b9a6262ee1b30900a6e5128bb5462831204e89", features = [
  "native-file-dialog",
] }
rune-notify = { git = "https://github.com/anomalyco/rune", rev = "d6b9a6262ee1b30900a6e5128bb5462831204e89" }
rune-update = { git = "https://github.com/anomalyco/rune", rev = "d6b9a6262ee1b30900a6e5128bb5462831204e89", features = [
  "packaging",
] }

[profile.dev]
debug = "line-tables-only"
split-debuginfo = "unpacked"
[profile.dev.package."*"]
opt-level = 2
debug = false

[profile.release]
opt-level = 3
lto = "thin"
codegen-units = 1
strip = "symbols"
```

- Every Rune crate uses the same URL and rev, or Cargo builds two copies with incompatible types. `rune pins sync` and `rune check` maintain this (`crates/rune-cli/README.md:20-40`).
- Toolchain 1.99.1, edition 2024 (`rust-toolchain.toml`). Copy that file.
- Rune's profiles do not reach your build; Cargo reads them only from your workspace root. Rune ships `opt-level = "s"` (`Cargo.toml:512-515`); compare size and frame time later.
- **Never use `opt-level = 1`**: Rune records a miscompile at that level with rustc 1.99.1 on aarch64 (`Cargo.toml:351-352`).
- Keep unwinding panics if you use `recover_panics`; `release-lean` sets `panic = "abort"` (`Cargo.toml:654-659`).
- Start with default features (`crates/rune/Cargo.toml:10`). Later try dropping media, terminal and web features with `default-features = false`; keep `accessibility`, `spellcheck`, `text-full`, `virtual-list`, `partial-damage` and `macos-standard-menus`. Extra: `tooling` for headless flags in release `:151`, `keys-overlay` for recordings `:155`, `hot` `:177`.
- Build time, one data point: the spike's first full build with these dev settings took about 3 minutes on a loaded M4 Pro, with a target directory of about 3 GB. Not measured: incremental and release builds.
- `rune dev` patches function bodies in place with Dioxus CLI 0.7.10 and feature `hot`; otherwise it restarts on change (`crates/rune-cli/README.md:20-22`). A changed state struct always restarts.

## 17. Project layout

```text
apps/native/
  Cargo.toml            workspace, pins, profiles; its own target dir
  rust-toolchain.toml
  crates/
    kisa-app/           bin: main.rs only; startup order, bundle metadata
    kisa-ui/            views, theme, motion, hotkeys, state, scenes   forbid(unsafe_code)
    kisa-host/          windows, placement, tray, menu, notifications, badge, login item, updates, credentials
    kisa-webview/       the only crate with unsafe: MailWebView, rule lists, snapshot, Dock progress
    kisa-mail/          engine: dialects, sync, MIME, ports            no Rune dependency
    kisa-store/         SQLite, migrations, search                     no Rune dependency
    kisa-demo/          sample mail for scenes and tests
```

- `kisa-mail` and `kisa-store` know nothing about Rune, so they compile and test fast and keep the boundary the TypeScript packages have now. They report through a trait or channel; `kisa-app` connects that to `AppHandle::update_if`.
- `kisa-ui` depends on a `MailBody` trait (html in; height, link and snapshot out), not on WebKit. Scenes use a fake.
- State: `struct Kisa { accounts, mailbox, settings, windows: HashMap<String, WindowState>, handle: Option<AppHandle<Kisa>>, .. }`. Keep `NativeView` and web view objects in a main-thread registry keyed by `(window, account, message)`: they are not `Send`, and `App::init_send` cannot carry them.
- Rune is pre-release and takes issues, not pull requests. Move the rev on purpose, with the scene snapshots as the check.

## 18. Prove these first, in this order

1. Real trackpad and mouse scrolling over a forwarded web view, with momentum and a wide message (14.6).
2. Keys after a click in the message (14.4).
3. The content rule list blocks every remote load before first paint (14.5).
4. Keychain round trip with a dummy secret in a signed bundle (10).
5. A notification with three actions, and a click that launches the app, from a signed bundle (8).
6. Thread open and close with a picture standing in for the body, next to an Electron recording (14.3).
7. An update from one signed test build to the next (12).
