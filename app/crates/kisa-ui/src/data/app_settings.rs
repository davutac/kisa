//! App-wide settings that the engine keeps, and whether Kisa opens at login.
//!
//! A change shows at once. If the engine refuses it, the value before it comes back, unless
//! something newer was chosen in the meantime.

use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{AppSettings, LoginItemSettings};

#[derive(Default)]
pub struct Settings {
    current: AppSettings,
    version: u64,
    login_item: Option<LoginItemSettings>,
    login_version: u64,
}

impl Settings {
    pub fn get(&self) -> &AppSettings {
        &self.current
    }

    /// `None` until it is read, and where the system offers no such setting.
    pub fn login_item(&self) -> Option<LoginItemSettings> {
        self.login_item
    }

    pub(crate) fn set_initial(&mut self, settings: AppSettings) {
        self.version += 1;
        self.current = settings;
    }
}

/// `update(ui, |settings| settings.run_in_background = false)`
pub fn update(ui: &mut Ui, change: impl FnOnce(&mut AppSettings)) {
    let settings = &mut ui.data.app_settings;
    let previous = settings.current.clone();
    change(&mut settings.current);
    settings.version += 1;
    let version = settings.version;
    let next = settings.current.clone();

    ui.ask(
        MAIN,
        |service, done| service.set_app_settings(next, done),
        move |ui, reply, _| {
            if version == ui.data.app_settings.version {
                ui.data.app_settings.current = reply.unwrap_or(previous);
            }
        },
    );
}

/// Asks the system anew. The settings page does it when it opens, since the user can change it in the
/// system's own settings.
pub fn refresh_login_item(ui: &mut Ui) {
    ui.data.app_settings.login_version += 1;
    let version = ui.data.app_settings.login_version;
    if !ui.service().launch_at_login_supported() {
        ui.data.app_settings.login_item = None;
        return;
    }
    ui.ask(
        MAIN,
        |service, done| service.login_item_settings(done),
        move |ui, reply, _| {
            if version == ui.data.app_settings.login_version {
                ui.data.app_settings.login_item = reply.ok();
            }
        },
    );
}

pub fn set_open_at_login(ui: &mut Ui, open_at_login: bool) {
    let settings = &mut ui.data.app_settings;
    let previous = settings.login_item;
    settings.login_item = Some(LoginItemSettings {
        open_at_login,
        requires_approval: false,
    });
    settings.login_version += 1;
    let version = settings.login_version;

    ui.ask(
        MAIN,
        |service, done| service.set_login_item_settings(open_at_login, done),
        move |ui, reply, _| {
            if version == ui.data.app_settings.login_version {
                ui.data.app_settings.login_item = reply.ok().or(previous);
            }
        },
    );
}
