//! The AI writing settings and the providers found on this computer.

use crate::shell::offer_styles;
use crate::ui::Ui;
use crate::windows::{MAIN, WindowId};
use kisa_contracts::{AiProviderStatus, AiSettings};
use rune::Tx;

#[derive(Default)]
pub struct Ai {
    providers: Vec<AiProviderStatus>,
    providers_error: Option<String>,
    is_loading_providers: bool,
    settings: Option<AiSettings>,
    settings_error: Option<String>,
    is_loading_settings: bool,
    /// Counts saves, so that only the newest one's answer is used.
    saves: u64,
}

impl Ai {
    pub fn providers(&self) -> &[AiProviderStatus] {
        &self.providers
    }

    pub fn providers_error(&self) -> Option<&str> {
        self.providers_error.as_deref()
    }

    pub fn is_loading_providers(&self) -> bool {
        self.is_loading_providers
    }

    /// `None` until they are read.
    pub fn settings(&self) -> Option<&AiSettings> {
        self.settings.as_ref()
    }

    pub fn settings_error(&self) -> Option<&str> {
        self.settings_error.as_deref()
    }

    pub fn is_loading_settings(&self) -> bool {
        self.is_loading_settings
    }
}

pub(crate) fn load(ui: &mut Ui) {
    load_settings(ui);
    refresh_providers(ui);
}

/// Reads the settings, or tries again after a failure. Does nothing while a read is under way.
pub fn load_settings(ui: &mut Ui) {
    if std::mem::replace(&mut ui.data.ai.is_loading_settings, true) {
        return;
    }
    ui.data.ai.settings_error = None;
    ui.ask(
        MAIN,
        |service, done| service.ai_settings(done),
        |ui, reply, _| {
            let ai = &mut ui.data.ai;
            ai.is_loading_settings = false;
            match reply {
                Ok(settings) => ai.settings = Some(settings),
                Err(error) => ai.settings_error = Some(error.message().to_owned()),
            }
            offer_styles(ui);
        },
    );
}

/// Looks for the providers' programs again. Does nothing while a search is under way.
pub fn refresh_providers(ui: &mut Ui) {
    if std::mem::replace(&mut ui.data.ai.is_loading_providers, true) {
        return;
    }
    ui.data.ai.providers_error = None;
    ui.ask(
        MAIN,
        |service, done| service.list_ai_providers(done),
        |ui, reply, _| {
            let ai = &mut ui.data.ai;
            ai.is_loading_providers = false;
            match reply {
                Ok(providers) => ai.providers = providers,
                Err(error) => ai.providers_error = Some(error.message().to_owned()),
            }
            offer_styles(ui);
        },
    );
}

/// Saves the settings. They change here only once the engine has them. `then` gets the refusal, or
/// `None` when they were saved or a newer save has taken over.
pub fn save_settings(
    ui: &mut Ui,
    win: WindowId,
    settings: AiSettings,
    then: impl FnOnce(&mut Ui, Option<String>, &mut Tx) + Send + 'static,
) {
    ui.data.ai.saves += 1;
    let number = ui.data.ai.saves;
    ui.ask(
        win,
        |service, done| service.update_ai_settings(settings, done),
        move |ui, reply, tx| {
            let refusal = match reply {
                _ if number != ui.data.ai.saves => None,
                Ok(settings) => {
                    ui.data.ai.settings = Some(settings);
                    ui.data.ai.settings_error = None;
                    None
                }
                Err(error) => Some(error.message().to_owned()),
            };
            then(ui, refusal, tx);
            offer_styles(ui);
        },
    );
}
