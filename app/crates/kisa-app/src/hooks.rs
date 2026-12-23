//! What Kisa does when the system or the user acts on the app as a whole.

use std::sync::atomic::Ordering;
use std::time::Duration;

use kisa_ui::ui::Ui;
use kisa_ui::windows::MAIN;
use rune::{
    App, CloseResponse, NetworkStatus, PowerEvent, QuitCleanup, QuitReason, QuitResponse, Tx,
};

use crate::running::running;

/// Four stages of ten seconds each, and some room.
const CLEANUP: Duration = Duration::from_secs(45);

pub fn install(app: App<Ui>) -> App<Ui> {
    // Kisa decides itself when it quits: see `on_close_request` and `Running::beside_changed`.
    app.keep_running()
        .on_close_request(on_close_request)
        .on_reopen(on_reopen)
        .on_power(on_power)
        .on_network_change(on_network_change)
        .on_quit_request_with_reason(on_quit_request)
        .on_quit(on_quit)
        .on_quit_cleanup(CLEANUP, on_quit_cleanup)
        .keep_visible_during_quit_cleanup(true)
}

fn on_close_request(ui: &mut Ui, tx: &mut Tx) -> CloseResponse {
    let app = running();
    let is_last = ui.windows.iter().all(|window| window.id == MAIN);

    if !is_last || app.runs_in_background() {
        app.hide_main(is_last);
    } else if app.ask_to_quit(ui, tx) {
        app.desktop.handle.hide();
        tx.request_quit();
    }

    CloseResponse::Defer
}

/// The Dock icon was clicked, or Kisa was launched again. Rune would bring back whichever window it
/// hid last.
fn on_reopen(_: &mut Ui, _: bool, _: &mut Tx) -> bool {
    running().show_main();

    true
}

fn on_power(_: &mut Ui, event: PowerEvent, _: &mut Tx) {
    if let PowerEvent::DidWake { .. } = event {
        running().kisa.computer_woke();
    }
}

fn on_network_change(_: &mut Ui, status: NetworkStatus, _: &mut Tx) {
    let was_online = running().is_online.swap(status.online, Ordering::SeqCst);

    if status.online && !was_online {
        running().kisa.came_online();
    }
}

fn on_quit_request(ui: &mut Ui, reason: QuitReason, tx: &mut Tx) -> QuitResponse {
    if reason == QuitReason::SessionEnd || running().ask_to_quit(ui, tx) {
        QuitResponse::Quit
    } else {
        QuitResponse::Defer
    }
}

fn on_quit(_: &mut Ui, _: &mut Tx) {
    // Else `on_quit_cleanup` follows, which takes the time it needs.
    if rune::session_ending() {
        running().finish_at_once();
    }
}

fn on_quit_cleanup(_: &mut Ui, cleanup: QuitCleanup, _: &mut Tx) {
    running().finish(cleanup);
}
