//! The menu bar icon, there while Kisa keeps running without windows.

use std::cell::RefCell;

use rune::tray::{Tray, TrayError, TrayEvent, TrayIcon, TrayItem, TraySpec};

use crate::profile::APP_ID;
use crate::running::running;

const ICON: &[u8] = include_bytes!("../assets/tray-icon.png");
/// In points. The picture is six wide for every five high, and drawn at twice its size.
const HEIGHT: f32 = if cfg!(target_os = "macos") {
    14.0
} else {
    16.0
};
const WIDTH: f32 = HEIGHT * 1.2;
const OPEN: &str = "open";
const QUIT: &str = "quit";

thread_local! {
    /// On the UI thread, where the system wants it.
    static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
}

/// Call it on the UI thread, once the app runs.
pub fn show(is_shown: bool) {
    TRAY.with_borrow_mut(|tray| {
        if !is_shown {
            *tray = None;
        } else if tray.is_none() {
            *tray = spec()
                .and_then(|spec| Tray::new(spec, chosen))
                .inspect_err(|error| tracing::warn!(%error, "there is no tray icon"))
                .ok();
        }
    });
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn spec() -> Result<TraySpec, TrayError> {
    let icon = TrayIcon::from_png_resized(ICON, (WIDTH * 2.0).ceil() as u32)?
        .point_size(WIDTH, HEIGHT)
        .template(cfg!(target_os = "macos"));
    let item = |id: &str, label: &str| TrayItem::Action {
        id: id.to_owned(),
        label: label.to_owned(),
        enabled: true,
    };

    Ok(TraySpec::new(APP_ID, "Kisa", icon)
        .tooltip("Kisa")
        .menu(vec![item(OPEN, "Open Kisa"), item(QUIT, "Quit")])
        .menu_on_primary_click(cfg!(target_os = "macos")))
}

fn chosen(event: TrayEvent) {
    match event {
        TrayEvent::Activate { .. } => running().show_main(),
        TrayEvent::Menu(id) if id == OPEN => running().show_main(),
        TrayEvent::Menu(id) if id == QUIT => running().desktop.handle.request_quit(),
        _ => {}
    }
}
