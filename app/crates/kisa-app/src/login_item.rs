//! Opening Kisa when the user signs in to the computer.

use kisa_contracts::LoginItemSettings;
use kisa_services::{LoginItem, LoginItemFailed};
use rune::login_item::{self, LoginItemStatus};

pub struct SystemLoginItem;

impl LoginItem for SystemLoginItem {
    fn is_supported(&self) -> bool {
        cfg!(any(target_os = "macos", target_os = "windows"))
    }

    fn read(&self) -> Result<LoginItemSettings, LoginItemFailed> {
        Ok(settings(login_item::status()))
    }

    fn set(&self, open_at_login: bool) -> Result<LoginItemSettings, LoginItemFailed> {
        login_item::set_enabled(open_at_login)
            .map(settings)
            .map_err(|_| LoginItemFailed)
    }
}

fn settings(status: LoginItemStatus) -> LoginItemSettings {
    LoginItemSettings {
        open_at_login: status == LoginItemStatus::Enabled,
        requires_approval: status == LoginItemStatus::RequiresApproval,
    }
}
