//! The menu bar beyond what Rune puts there itself: the app menu, Edit and Window.
//!
//! There is no Reload: it would take the reply shortcuts.

use kisa_ui::hotkeys::plain_paste;
use kisa_ui::prefs::ZOOM_STEP;
use kisa_ui::ui::Ui;
use rune::{App, MenuItem, Shortcut, Tx};

const ZOOM_IN: &str = "Zoom In";

/// Call it once the menu bar is there. Rune names keys by their place on an American keyboard, where
/// plus is the equals key, so elsewhere another key would zoom in. `AppKit` goes by the character: it
/// gets the plus, and the equals sign for keyboards that need Shift for one, as Chromium does.
#[cfg(target_os = "macos")]
pub fn name_plus_key() {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSApplication;
    use objc2_foundation::{NSCopying, NSString};

    let view = MainThreadMarker::new()
        .and_then(|main| NSApplication::sharedApplication(main).mainMenu())
        .and_then(|bar| bar.itemWithTitle(&NSString::from_str("View")))
        .and_then(|item| item.submenu());
    let Some(view) = view else {
        return;
    };
    let Some(zoom_in) = view.itemWithTitle(&NSString::from_str(ZOOM_IN)) else {
        return;
    };
    let equals = zoom_in.copy();
    for (item, key) in [(&zoom_in, "+"), (&equals, "=")] {
        item.setAllowsAutomaticKeyEquivalentLocalization(false);
        item.setKeyEquivalent(&NSString::from_str(key));
    }
    equals.setHidden(true);
    equals.setAllowsKeyEquivalentWhenHidden(true);
    view.addItem(&equals);
}

#[cfg(not(target_os = "macos"))]
pub fn name_plus_key() {}

pub fn install(app: App<Ui>) -> App<Ui> {
    app.menu_item(item("Actual Size", "mod+0", |ui, _| {
        ui.prefs.set_zoom_level(0.0);
    }))
    .menu_item(item(ZOOM_IN, "mod+plus", |ui, _| zoom(ui, ZOOM_STEP)))
    .menu_item(item("Zoom Out", "mod+minus", |ui, _| zoom(ui, -ZOOM_STEP)))
    .menu_item(
        item("Paste and Match Style", "mod+alt+shift+v", |_, tx| {
            tx.send_key(plain_paste());
        })
        .menu("Edit")
        .after("paste:"),
    )
    .menu_item(item(
        "Toggle Full Screen",
        if cfg!(target_os = "macos") {
            "ctrl+cmd+f"
        } else {
            "f11"
        },
        |_, tx| tx.toggle_full_screen(),
    ))
}

fn zoom(ui: &mut Ui, step: f32) {
    let level = ui.prefs.zoom_level() + step;
    ui.prefs.set_zoom_level(level);
}

fn item(title: &str, keys: &str, action: fn(&mut Ui, &mut Tx)) -> MenuItem<Ui> {
    let item = MenuItem::new(title, action).menu("View");

    match keys.parse::<Shortcut>() {
        Ok(shortcut) => item.key_equivalent(shortcut),
        Err(_) => item,
    }
}
