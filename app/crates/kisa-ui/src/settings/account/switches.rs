//! The settings of an account that are on or off. A switch turns once the engine has the change.

use super::super::rows::build;
use super::super::target::Setting;
use super::super::{is_on_page, state};
use super::{titled, view};
use crate::data::account_settings;
use crate::labels::{Model, model};
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{AccountId, AccountSettings, AccountSettingsUpdate};
use kisa_kit::Look;
use kisa_kit::font;
use kisa_kit::ui::settings::SettingsRow;
use kisa_kit::ui::switch::Switch;
use rune::{El, Tx, text};

type Update = fn(AccountId, bool) -> AccountSettingsUpdate;

pub(super) fn notifications(ui: &Ui, look: Look, settings: &AccountSettings) -> El {
    let title = "New email notifications";
    switch(
        ui,
        look,
        (Setting::Notifications, title),
        titled(
            look,
            title,
            "Show a system notification when new unread mail arrives for this account.",
        ),
        (&settings.account_id, settings.notifications_enabled),
        |account_id, enabled| AccountSettingsUpdate::Notifications {
            account_id,
            enabled,
        },
    )
}

pub(super) fn categorization(ui: &Ui, look: Look, settings: &AccountSettings) -> El {
    let title = "Automatic categorization";
    let mut row = titled(
        look,
        title,
        "Add up to three existing labels when they are a good fit for a new conversation. Kisa \
         sends bounded email context and this account's label names to the AI provider chosen on \
         the AI page.",
    );
    if settings.categorization_enabled && model(ui) == Model::Missing {
        row = row.child(
            text(
                "Choose an available AI provider and model on the AI page. New conversations \
                 received while AI is unavailable will not be retried.",
            )
            .font(font::sized(14.0, font::leading::SNUG))
            .color(look.theme.destructive)
            .wrap()
            .role("alert"),
        );
    }
    switch(
        ui,
        look,
        (Setting::Categorization, title),
        row,
        (&settings.account_id, settings.categorization_enabled),
        |account_id, enabled| AccountSettingsUpdate::Categorization {
            account_id,
            enabled,
        },
    )
}

pub(super) fn system_labels(ui: &Ui, look: Look, settings: &AccountSettings) -> El {
    let title = "System labels";
    switch(
        ui,
        look,
        (Setting::SystemLabels, title),
        titled(
            look,
            title,
            "Show the labels your mail service assigns itself, such as Inbox, Sent and Important, \
             on threads from this account.",
        ),
        (&settings.account_id, settings.show_system_labels),
        |account_id, show| AccountSettingsUpdate::SystemLabels { account_id, show },
    )
}

fn switch(
    ui: &Ui,
    look: Look,
    (setting, title): (Setting, &str),
    row: SettingsRow,
    (account_id, on): (&AccountId, bool),
    update: Update,
) -> El {
    // Named after the account too, as its heading names it.
    let account = ui.data.accounts.get(account_id);
    let who = account
        .and_then(|account| account.display_name.as_deref())
        .unwrap_or(account_id.as_str());
    let of = account_id.clone();
    let is_saving = ui.main().settings.view.account.saving.contains(&setting);
    let switch = Switch::new(
        format!("{}-switch", setting.key()),
        format!("{title} {who}"),
        on,
    )
    .disabled(is_saving)
    .on_toggle(move |ui: &mut Ui, _: &mut Tx| save(ui, setting, update(of.clone(), !on)));
    build(ui, look, setting, row.action(switch.build(look)))
}

fn save(ui: &mut Ui, setting: Setting, update: AccountSettingsUpdate) {
    view(ui).saving.push(setting);
    let visit = state(ui).visit;
    ui.ask(
        MAIN,
        |service, done| service.update_account_settings(MAIN, update, done),
        move |ui, reply, tx| {
            if is_on_page(ui, visit) {
                view(ui).saving.retain(|other| *other != setting);
            }
            match reply {
                Ok(settings) => account_settings::changed(ui, Ok(settings)),
                Err(error) => ui.show_error(MAIN, error.message(), tx),
            }
        },
    );
}
