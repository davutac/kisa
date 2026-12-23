//! The menu bar icon, there while Kisa keeps running without windows.

use std::cell::{Cell, RefCell};

use rune::tray::{Tray, TrayError, TrayEvent, TrayIcon, TrayItem, TraySpec};

use kisa_ui::nav::Shortcut;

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
const INBOX: &str = "inbox";
const NEW_EMAIL: &str = "new-email";
const CHECK_MAIL: &str = "check-mail";
const SETTINGS: &str = "settings";
const QUIT: &str = "quit";

thread_local! {
    /// On the UI thread, where the system wants it.
    static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
    /// Kept while there is no icon, for the menu of the next one.
    static UNREAD: Cell<u32> = const { Cell::new(0) };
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

/// Says in the menu how many conversations in the Inbox are unread. Call it on the UI thread.
pub fn set_unread(count: u32) {
    if UNREAD.replace(count) != count {
        TRAY.with_borrow(|tray| {
            if let Some(tray) = tray {
                tray.set_menu(menu(count));
            }
        });
    }
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn spec() -> Result<TraySpec, TrayError> {
    let icon = TrayIcon::from_png_resized(ICON, (WIDTH * 2.0).ceil() as u32)?
        .point_size(WIDTH, HEIGHT)
        .template(cfg!(target_os = "macos"));

    Ok(TraySpec::new(APP_ID, "Kisa", icon)
        .tooltip("Kisa")
        .menu(menu(UNREAD.get()))
        .menu_on_primary_click(cfg!(target_os = "macos")))
}

fn menu(unread: u32) -> Vec<TrayItem> {
    let item = |id: &str, label: &str| TrayItem::Action {
        id: id.to_owned(),
        label: label.to_owned(),
        enabled: true,
    };
    let inbox = match unread {
        0 => "Inbox".to_owned(),
        count => format!("Inbox ({count} unread)"),
    };

    vec![
        item(OPEN, "Open Kisa"),
        TrayItem::Separator,
        item(INBOX, &inbox),
        item(NEW_EMAIL, "New Email"),
        item(CHECK_MAIL, "Check for New Mail"),
        TrayItem::Separator,
        item(SETTINGS, "Settings…"),
        item(QUIT, "Quit Kisa"),
    ]
}

fn chosen(event: TrayEvent) {
    let app = running();
    match event {
        TrayEvent::Activate { .. } => app.show_main(),
        TrayEvent::Menu(id) => match id.as_str() {
            OPEN => app.show_main(),
            INBOX => app.show_main_at(Shortcut::Inbox),
            NEW_EMAIL => app.show_main_at(Shortcut::NewEmail),
            CHECK_MAIL => app.kisa.check_mail(),
            SETTINGS => app.show_main_at(Shortcut::Settings),
            QUIT => app.desktop.handle.request_quit(),
            _ => {}
        },
        _ => {}
    }
}
