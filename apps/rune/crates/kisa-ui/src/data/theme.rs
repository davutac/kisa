//! Dark, light, or as the system is.

use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::AppTheme;
use rune::ColorScheme;

/// What the views are drawn in; `root` hands it to `Look::read`.
pub fn scheme(ui: &Ui) -> ColorScheme {
    match ui.prefs.theme() {
        AppTheme::Dark => ColorScheme::Dark,
        AppTheme::Light => ColorScheme::Light,
        AppTheme::System => ColorScheme::System,
    }
}

/// Chooses a theme, remembers it, and has the parts the system draws follow it.
pub fn set(ui: &mut Ui, theme: AppTheme) {
    ui.prefs.set_theme(theme);
    announce(ui);
}

/// Tells the engine which theme is in use. Its answer changes nothing here: the choice stands.
pub(crate) fn announce(ui: &Ui) {
    let theme = ui.prefs.theme();
    ui.ask(
        MAIN,
        |service, done| service.set_app_theme(theme, done),
        |_, _, _| {},
    );
}
