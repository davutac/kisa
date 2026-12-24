//! General: how Kisa looks and runs, and how it sends.

use super::rows::{BUTTON_SIDE, build, quiet, switch};
use super::state;
use super::target::Setting;
use crate::data::{app_settings, theme, updates};
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{AppTheme, UndoSendSeconds, UpdateStatus};
use kisa_kit::icons::lucide::{DOWNLOAD, MONITOR, MOON, REFRESH_CW, SUN};
use kisa_kit::ui::button::{Button, Size, Variant};
use kisa_kit::ui::menu::{Menu, MenuItem, MenuState, MenuWidth, value_button};
use kisa_kit::ui::settings::{SettingsRow, settings_page, settings_rows, settings_section};
use kisa_kit::ui::switch::Switch;
use kisa_kit::{Look, font, spinner::spinner};
use rune::{Align, El, Icon, col, el, row, text};

#[derive(Default)]
pub(crate) struct State {
    theme: MenuState,
    undo_send: MenuState,
}

pub(super) fn page(ui: &Ui, look: Look, layer: &mut Vec<El>) -> El {
    let settings = ui.data.app_settings.get();
    let appearance = settings_rows(
        look,
        [
            build(
                ui,
                look,
                Setting::Theme,
                SettingsRow::new(look, "Theme")
                    .description(look, "Choose how the app appears")
                    .action(theme_menu(ui, look, layer)),
            ),
            switch(
                ui,
                look,
                Setting::Animations,
                (
                    "Animations",
                    "Turn off animations and transitions to reduce lag.",
                ),
                |key| {
                    Switch::new(key, "Animations", settings.animations_enabled).on_toggle(quiet(
                        |ui| {
                            app_settings::update(ui, |settings| {
                                settings.animations_enabled = !settings.animations_enabled;
                            });
                        },
                    ))
                },
            ),
        ],
    );

    let mut system = Vec::new();
    if ui.service().launch_at_login_supported() {
        system.push(launch_at_login(ui, look));
    }
    system.push(switch(
        ui,
        look,
        Setting::RunInBackground,
        (
            "Run in background",
            "Keep Kisa running in the system tray after closing the window so mail notifications \
             continue.",
        ),
        |key| {
            Switch::new(key, "Run in background", settings.run_in_background).on_toggle(quiet(
                |ui| {
                    app_settings::update(ui, |settings| {
                        settings.run_in_background = !settings.run_in_background;
                    });
                },
            ))
        },
    ));
    system.push(updates_row(ui, look));

    let threads = switch(
        ui,
        look,
        Setting::ThreadWindows,
        (
            "Always open threads in new windows",
            "Open conversations in their own window instead of over the mailbox.",
        ),
        |key| {
            let name = "Always open threads in new windows";
            Switch::new(key, name, settings.open_threads_in_new_windows).on_toggle(quiet(|ui| {
                app_settings::update(ui, |settings| {
                    settings.open_threads_in_new_windows = !settings.open_threads_in_new_windows;
                });
            }))
        },
    );
    let sending = undo_send(ui, look, layer);
    settings_page([
        settings_section(look, "Appearance", None, appearance),
        settings_section(look, "System", None, settings_rows(look, system)),
        settings_section(look, "Conversations", None, settings_rows(look, [threads])),
        settings_section(look, "Sending", None, settings_rows(look, [sending])),
        versions(ui, look),
    ])
}

fn theme_menu(ui: &Ui, look: Look, layer: &mut Vec<El>) -> El {
    let current = ui.prefs.theme();
    let face = |theme: AppTheme| -> (&'static str, &'static Icon) {
        match theme {
            AppTheme::Light => ("Light", &SUN),
            AppTheme::Dark => ("Dark", &MOON),
            AppTheme::System => ("System", &MONITOR),
        }
    };
    let item = |theme: AppTheme| {
        let (label, art) = face(theme);
        MenuItem::radio(label, label, theme == current)
            .icon(art)
            .closes(true)
            .on_select(quiet(move |ui| theme::set(ui, theme)))
    };
    let (label, art) = face(current);
    Menu::new("settings-theme")
        .align(Align::End)
        .width(MenuWidth::Fit)
        .item(item(AppTheme::Light))
        .item(item(AppTheme::Dark))
        .separator()
        .item(item(AppTheme::System))
        .build(
            look,
            Button::new("settings-theme")
                .label(label)
                .name(format!("Change theme, current theme is {label}"))
                .variant(Variant::Secondary)
                .icon(art)
                .px(BUTTON_SIDE),
            &ui.main().settings.view.general.theme,
            |ui: &mut Ui| &mut state(ui).view.general.theme,
            layer,
        )
}

fn launch_at_login(ui: &Ui, look: Look) -> El {
    let item = ui.data.app_settings.login_item();
    let description = if item.is_some_and(|item| item.requires_approval) {
        "Allow Kisa in System Settings to finish enabling this."
    } else {
        "Start Kisa when you sign in to your computer."
    };
    let is_on = item.is_some_and(|item| item.open_at_login);
    switch(
        ui,
        look,
        Setting::LaunchAtLogin,
        ("Launch at login", description),
        |key| {
            Switch::new(key, "Launch at login", is_on)
                .disabled(item.is_none())
                .on_toggle(quiet(move |ui| {
                    app_settings::set_open_at_login(ui, !is_on);
                }))
        },
    )
}

fn updates_row(ui: &Ui, look: Look) -> El {
    let description = "Check whether a newer version is available";
    let button = |label: &str| {
        Button::new("settings-updates")
            .label(label.to_owned())
            .name("Updates")
            .px(BUTTON_SIDE)
            .description(description)
            .variant(Variant::Secondary)
    };
    let busy = |label: &str| {
        let ink = look.theme.secondary_foreground;
        button(label)
            .start(spinner(look, Size::Default.icon()).color(ink))
            .disabled(true)
    };
    let button = match ui.data.updates.status() {
        UpdateStatus::Available { .. } => button("Download Update")
            .icon(&DOWNLOAD)
            .on_press(quiet(|ui| updates::download(ui))),
        UpdateStatus::Ready { version } => {
            let version = version.clone();
            button("Install Update")
                .icon(&DOWNLOAD)
                .on_press(quiet(move |ui| updates::install(ui, MAIN, &version)))
        }
        UpdateStatus::Downloading { .. } => busy("Downloading"),
        UpdateStatus::Unsupported => button("Unavailable").icon(&REFRESH_CW).disabled(true),
        UpdateStatus::Checking | UpdateStatus::Idle if ui.data.updates.is_checking() => {
            busy("Checking")
        }
        UpdateStatus::Checking | UpdateStatus::Idle => button("Check for Updates")
            .icon(&REFRESH_CW)
            .on_press(quiet(|ui| updates::check(ui, MAIN))),
    };
    build(
        ui,
        look,
        Setting::Updates,
        SettingsRow::new(look, "Updates")
            .description(look, description)
            .action(button.build(look)),
    )
}

const UNDO_SEND: [(UndoSendSeconds, &str); 5] = [
    (UndoSendSeconds::S0, "Off"),
    (UndoSendSeconds::S5, "5 seconds"),
    (UndoSendSeconds::S10, "10 seconds"),
    (UndoSendSeconds::S20, "20 seconds"),
    (UndoSendSeconds::S30, "30 seconds"),
];

fn undo_send(ui: &Ui, look: Look, layer: &mut Vec<El>) -> El {
    let current = ui.data.app_settings.get().undo_send;
    let label = UNDO_SEND
        .into_iter()
        .find(|(seconds, _)| *seconds == current)
        .map_or("", |(_, label)| label);
    let menu = Menu::new("settings-undo-send")
        .align(Align::End)
        .entries(UNDO_SEND.map(|(seconds, label)| {
            MenuItem::radio(label, label, seconds == current)
                .on_select(quiet(move |ui| {
                    app_settings::update(ui, |settings| settings.undo_send = seconds);
                }))
                .into()
        }))
        .build(
            look,
            value_button(look, format!("Undo send, {label}"), label),
            &ui.main().settings.view.general.undo_send,
            |ui: &mut Ui| &mut state(ui).view.general.undo_send,
            layer,
        );
    build(
        ui,
        look,
        Setting::UndoSend,
        SettingsRow::new(look, "Undo send")
            .description(
                look,
                "Wait this long before a message leaves, so you can take it back. Quitting Kisa \
                 sends it at once.",
            )
            .action(menu),
    )
}

/// What Kisa is made of. Electron, Chromium and Node have no counterpart here but Rune.
fn versions(ui: &Ui, look: Look) -> El {
    let info = ui.service().app_info();
    let version = |name: &str, version: &str| {
        // The bullet hangs in the gap before the text.
        row()
            .role("listitem")
            .child(
                el().absolute(-11.0, 6.0)
                    .w(4.0)
                    .h(4.0)
                    .radius(2.0)
                    .fill(look.theme.popover_foreground)
                    .a11y_hidden(),
            )
            .child(text(format!("{name} v{version}")).font(font::XS))
    };
    let mut list = row()
        .items_center()
        .justify_center()
        .gap(20.0)
        .padding(8.0)
        .opacity(0.45)
        .color(look.theme.popover_foreground)
        .role("list")
        .child(version("Kisa", &info.version));
    if !info.rune_revision.is_empty() {
        list = list.child(version("Rune", &info.rune_revision));
    }
    col().items_stretch().child(list)
}
