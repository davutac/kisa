//! Kisa: puts the services behind the windows, and both on the desktop.

// Else Windows opens a console beside the app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod brands;
mod desktop;
mod hooks;
mod login_item;
mod menu;
mod notifications;
mod places;
mod prefs;
mod profile;
mod running;
mod start;
mod tray;

use std::process::ExitCode;

use kisa_updates::released::Errand;

fn main() -> ExitCode {
    // An update starts the new version while the one in use still has the mailbox open. Such a launch
    // must not get any further.
    match kisa_updates::released::run_errand(start::RELEASE) {
        None => {}
        Some(Errand::Done) => return ExitCode::SUCCESS,
        Some(Errand::NotInstalled) => {
            warn(
                "Kisa could not be installed.",
                "Close Kisa if it is open, and run the setup file again.",
            );

            return ExitCode::FAILURE;
        }
    }

    rune::handoff::init();

    match start::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "Kisa cannot start");
            warn("Kisa could not start.", &error.to_string());

            ExitCode::FAILURE
        }
    }
}

/// Before there is a window, or when there will be none.
fn warn(what: &str, detail: &str) {
    rune::MessageDialog::warning(what)
        .title("Kisa")
        .detail(detail)
        .show();
}
