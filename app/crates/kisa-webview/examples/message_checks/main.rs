//! Live checks of the message view, against WebKit or WebView2 itself. It opens one small window, sends that
//! window its own input, prints PASS or FAIL for each check and closes.
//!
//! ```sh
//! cargo run -p kisa-webview --example message_checks -- [folder for pictures]
//! ```
//!
//! On Linux it needs `kisa-message-view` built first, `xdotool` and `xclip`, and a display to itself:
//!
//! ```sh
//! cargo build -p kisa-message-view
//! xvfb-run -s "-screen 0 1280x800x24" cargo run -p kisa-webview --example message_checks
//! ```
//!
//! On Windows it takes the pointer, the keyboard and the clipboard while it runs.
//!
//! Only loopback addresses are used, and on a Mac the user's clipboard is not touched.

mod checks;
mod driver;
#[cfg_attr(target_os = "linux", path = "native_linux.rs")]
#[cfg_attr(target_os = "macos", path = "native_mac.rs")]
#[cfg_attr(windows, path = "native_windows.rs")]
mod native;
mod servers;

fn main() {
    use rune::{App, AppSpec};

    let folder = tempfile::tempdir().expect("a temporary folder");
    let pictures = std::env::args_os().nth(1).map(std::path::PathBuf::from);

    if let Some(pictures) = &pictures {
        std::fs::create_dir_all(pictures).expect("a folder for pictures");
    }

    let rules = folder.path().join("rules");
    std::fs::create_dir_all(&rules).expect("a folder for the rules");
    kisa_webview::set_rules_directory(&rules);
    kisa_webview::make_room_for_messages();
    // Else Rune ends the process with the last window, and always as a success.
    rune::orderly_exit();

    let app = App::new(AppSpec {
        on_key: Some(driver::on_key),
        ..AppSpec::new(
            driver::TITLE,
            (driver::WIDTH, 520.0),
            driver::init,
            driver::view,
        )
    });
    let handle = app.handle();
    let main = handle.clone();
    kisa_webview::set_main_thread(move |job| main.update(move |_, tx| job(tx)));
    let (send, receive) = std::sync::mpsc::channel();

    app.on_ready(move |window| {
        let handle = handle.clone();
        let window = window.clone();
        handle.update(move |state, _| state.window = Some(window));
        let send = send.clone();
        let unprotected = folder.path().join("plain");
        std::fs::create_dir_all(&unprotected).expect("a folder for the plain view's rules");
        let pictures = pictures.clone();

        std::thread::spawn(move || {
            let quit = handle.clone();
            let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                checks::run(handle, unprotected, pictures)
            }));
            let _ = send.send(run.unwrap_or(1));
            quit.update(|_, tx| tx.quit());
        });
    })
    .run();

    std::process::exit(match receive.try_recv() {
        Ok(0) => 0,
        _ => 1,
    });
}
