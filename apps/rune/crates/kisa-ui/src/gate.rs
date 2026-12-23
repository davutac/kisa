//! What stands before the mailbox: starting, a start that failed, signing in, and quitting.

use crate::ui::Ui;
use crate::windows::MAIN;
use crate::{data, startup};
use kisa_contracts::StartupReply;
use rune::Tx;

#[derive(Default)]
pub struct Gate {
    pub(crate) stage: Stage,
    /// A database from before the mail engine is on disk, so the login screen says what was left.
    pub(crate) has_legacy_database: bool,
    pub(crate) is_closing: bool,
}

#[derive(Default)]
pub(crate) enum Stage {
    #[default]
    Starting,
    /// What went wrong, worded for the user.
    Failed(String),
    /// No account is connected.
    Login(Box<startup::Login>),
    Open,
}

impl Gate {
    /// Whether the mailbox and its commands can be reached.
    pub fn is_open(&self) -> bool {
        matches!(self.stage, Stage::Open) && !self.is_closing
    }

    /// Whether the app is quitting, which covers every window.
    pub fn is_closing(&self) -> bool {
        self.is_closing
    }

    /// The login screen, while it shows.
    pub fn login_mut(&mut self) -> Option<&mut startup::Login> {
        match &mut self.stage {
            Stage::Login(login) => Some(login),
            _ => None,
        }
    }
}

/// Starts the engine, and does so again when Retry is pressed.
pub(crate) fn start(ui: &mut Ui) {
    ui.main_mut().gate.stage = Stage::Starting;
    ui.ask_bare(MAIN, |service, done| service.start_app(done), started);
}

fn started(ui: &mut Ui, reply: StartupReply, _: &mut Tx) {
    match reply {
        StartupReply::Failed { message, .. } => fail(ui, message),
        StartupReply::Ready {
            app_settings,
            legacy_database_notice,
        } => {
            ui.main_mut().gate.has_legacy_database = legacy_database_notice;
            ui.data.app_settings.set_initial(app_settings);
            data::load_app(ui);
            data::theme::announce(ui);
            ui.ask(
                MAIN,
                |service, done| service.list_accounts(done),
                |ui, reply, tx| match reply {
                    Ok(accounts) => data::accounts::set(ui, accounts, tx),
                    Err(error) => fail(ui, error.message().to_owned()),
                },
            );
        }
    }
}

fn fail(ui: &mut Ui, message: String) {
    let message = if message.is_empty() {
        "Could not start the app".to_owned()
    } else {
        message
    };
    ui.main_mut().gate.stage = Stage::Failed(message);
}

/// The accounts are known: the login screen while there is none, else the mailbox.
pub(crate) fn accounts_changed(ui: &mut Ui) {
    let has_accounts = !ui.data.accounts.is_empty();
    match (&ui.main().gate.stage, has_accounts) {
        (Stage::Open, true) | (Stage::Login(_), false) => {}
        (_, true) => {
            ui.main_mut().gate.stage = Stage::Open;
            announce_outcomes(ui, true);
        }
        (_, false) => {
            let was_open = ui.main().gate.is_open();
            let login = Box::new(new_login(ui));
            let main = ui.main_mut();
            if was_open {
                // Whatever was open belonged to accounts that are gone.
                *main = crate::windows::Main {
                    gate: std::mem::take(&mut main.gate),
                    ..Default::default()
                };
            }
            main.gate.stage = Stage::Login(login);
            if was_open {
                announce_outcomes(ui, false);
            }
        }
    }
}

fn new_login(ui: &Ui) -> startup::Login {
    if ui.clock.is_fixed() {
        // The same drift in every picture of the scene.
        let tiles = startup::Tiles::with_dice(startup::Dice::seeded(7));
        return startup::Login::with_tiles(&ui.images, tiles);
    }
    startup::Login::new(&ui.images)
}

/// Outcomes of scheduled mail come here only while there is a mailbox to show them over. Until then
/// the engine keeps them.
fn announce_outcomes(ui: &Ui, ready: bool) {
    ui.ask(
        MAIN,
        |service, done| service.set_scheduled_outcome_readiness(MAIN, ready, done),
        |_, _, _| {},
    );
}
