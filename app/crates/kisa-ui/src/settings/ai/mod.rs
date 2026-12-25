//! AI writing: which provider writes, with which model and effort, and the user's instructions.

mod instructions;
mod view;

use super::rows::{build, quiet, switch};
use super::target::{Setting, findable, is_lit};
use super::{is_on_page, state};
use crate::data;
use crate::ui::Ui;
use crate::windows::MAIN;
use instructions::Kind;
use kisa_contracts::{AiModel, AiProvider, AiProviderStatus, AiSettings};
use kisa_kit::icons::{self, lucide::REFRESH_CW};
use kisa_kit::motion::pulse;
use kisa_kit::paint::radius;
use kisa_kit::theme::pct;
use kisa_kit::ui::button::{Button, Size, Variant};
use kisa_kit::ui::menu::{Entry, Menu, MenuItem, MenuState, MenuWidth, value_button};
use kisa_kit::ui::radio::{Radio, radio_group};
use kisa_kit::ui::settings::{SettingsRow, settings_page, settings_rows, settings_section};
use kisa_kit::ui::switch::Switch;
use kisa_kit::{Look, font};
use rune::{Align, El, col, el, row, text};
use view::{PROVIDERS, name, present};

#[derive(Default)]
pub(super) struct State {
    /// Choices that are not saved yet, or could not be. Without any the page follows the settings.
    draft: Option<AiSettings>,
    models: [MenuState; 3],
    reasonings: [MenuState; 3],
    editor: Option<instructions::Editor>,
}

impl State {
    pub fn is_editing(&self) -> bool {
        self.editor.is_some()
    }
}

fn ai(ui: &mut Ui) -> &mut State {
    &mut state(ui).view.ai
}

pub(super) fn arrived(ui: &mut Ui) {
    if ui.data.ai.settings().is_none() {
        data::ai::load_settings(ui);
    }
}

/// The settings as the page shows them.
fn current(ui: &Ui) -> Option<&AiSettings> {
    let draft = ui.main().settings.view.ai.draft.as_ref();
    draft.or_else(|| ui.data.ai.settings())
}

/// Every change is saved at once. A refused one stays on the page, to be tried again with the next.
fn change(ui: &mut Ui, change: impl FnOnce(&mut AiSettings)) {
    let Some(before) = current(ui) else {
        return;
    };
    let mut settings = before.clone();
    change(&mut settings);
    if settings == *before {
        return;
    }
    ai(ui).draft = Some(settings.clone());
    let visit = state(ui).visit;
    data::ai::save_settings(ui, MAIN, settings, move |ui, refusal, tx| {
        // Once the page is gone nobody is left to tell.
        if !is_on_page(ui, visit) {
            return;
        }
        match refusal {
            Some(message) => ui.show_error(MAIN, message, tx),
            None => {
                let is_saved = ui.data.ai.settings() == ui.main().settings.view.ai.draft.as_ref();
                if is_saved {
                    ai(ui).draft = None;
                }
            }
        }
    });
}

pub(super) fn page(ui: &Ui, look: Look, layer: &mut Vec<El>) -> El {
    let Some(settings) = current(ui) else {
        return settings_page([settings_rows(look, [unavailable(ui, look)])]);
    };
    if let Some(editor) = &ui.main().settings.view.ai.editor {
        instructions::dialog(ui, look, editor, layer);
    }
    let instructions = [
        (
            Setting::ReplyInstructions,
            Kind::Reply,
            "Controls how AI-drafted replies should be written.",
        ),
        (
            Setting::CleanupInstructions,
            Kind::Cleanup,
            "Controls how AI should improve a draft.",
        ),
    ]
    .map(|(setting, kind, description)| {
        build(
            ui,
            look,
            setting,
            SettingsRow::new(look, kind.title())
                .description(look, description)
                .action(
                    Button::new(format!("{}-edit", setting.key()))
                        .label("Edit")
                        .name(format!("Edit {}", kind.title()))
                        .variant(Variant::Secondary)
                        .on_press(quiet(move |ui| instructions::open(ui, kind)))
                        .build(look),
                ),
        )
    });
    let may_read = settings.may_read_mailbox;
    let questions = switch(
        ui,
        look,
        Setting::MayReadMailbox,
        (
            "Answer questions about your mail",
            "When you ask your mailbox something in the search bar, the AI model searches your mail and \
             reads the conversations it picks. It cannot change anything.",
        ),
        |key| {
            Switch::new(key, "Answer questions about your mail", may_read).on_toggle(quiet(|ui| {
                change(ui, |settings| {
                    settings.may_read_mailbox = !settings.may_read_mailbox;
                });
            }))
        },
    );
    settings_page([
        providers(ui, look, settings, layer),
        settings_section(look, "Your mailbox", None, settings_rows(look, [questions])),
        settings_section(
            look,
            "Instructions",
            None,
            settings_rows(look, instructions),
        ),
    ])
}

fn unavailable(ui: &Ui, look: Look) -> El {
    if ui.data.ai.is_loading_settings() {
        return SettingsRow::new(look, "Loading AI settings…").build(look);
    }
    let mut row = SettingsRow::new(look, "AI settings are unavailable");
    if let Some(error) = ui.data.ai.settings_error() {
        row = row.description(look, error);
    }
    row.action(
        Button::new("ai-settings-again")
            .label("Try again")
            .variant(Variant::Secondary)
            .on_press(quiet(data::ai::load_settings))
            .build(look),
    )
    .build(look)
}

// ---------------------------------------------------------------- Providers

fn providers(ui: &Ui, look: Look, settings: &AiSettings, layer: &mut Vec<El>) -> El {
    let theme = look.theme;
    let is_loading = ui.data.ai.is_loading_providers();
    let refresh = Button::new("ai-providers-refresh")
        .name("Refresh AI providers")
        .variant(Variant::Ghost)
        .size(Size::Icon)
        .disabled(is_loading)
        .on_press(quiet(data::ai::refresh_providers));
    let refresh = if is_loading {
        let art = icons::stroke(&REFRESH_CW, 14.0, 2.0).color(theme.foreground);
        refresh.child(match look.motion.spin() {
            Some(spin) => art.key("refreshing").looping(spin),
            None => art,
        })
    } else {
        refresh.icon(&REFRESH_CW)
    };
    let header = row()
        .items_start()
        .justify_between()
        .gap(16.0)
        .child(
            col()
                .items_stretch()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text("Provider")
                        .font(font::semibold(font::SM))
                        .color(theme.popover_foreground)
                        .pl(20.0)
                        .role("heading")
                        .level(3),
                )
                .child(
                    text(
                        "Use an existing CLI subscription for replies, draft cleanup, categorization, \
                         search and questions about your mail.",
                    )
                    .font(font::SM)
                    .color(theme.muted_foreground)
                    .wrap()
                    .max_w(672.0)
                    .pl(20.0),
                ),
        )
        .child(refresh.build(look).mt(2.0).help("Refresh AI providers"));

    let rows = PROVIDERS
        .iter()
        .enumerate()
        .map(|(at, provider)| provider_row(ui, look, settings, (at, *provider), layer))
        .collect::<Vec<_>>();
    let mut section = col()
        .items_stretch()
        .w_full()
        .gap(12.0)
        .role("region")
        .label("Provider")
        .child(header)
        .child(
            radio_group("AI provider used for generation")
                .items_stretch()
                .child(settings_rows(look, rows)),
        );
    if let Some(error) = ui.data.ai.providers_error() {
        section = section.child(
            text(error.to_owned())
                .font(font::XS)
                .color(theme.destructive)
                .wrap()
                .px(20.0)
                .role("alert"),
        );
    }
    if is_lit(ui, Setting::Provider) {
        section = section.radius(radius::XL).fill(theme.muted);
    }
    findable(ui, Setting::Provider, section)
}

fn provider_row(
    ui: &Ui,
    look: Look,
    settings: &AiSettings,
    (at, provider): (usize, AiProvider),
    layer: &mut Vec<El>,
) -> El {
    let theme = look.theme;
    let all = ui.data.ai.providers();
    let status = all.iter().find(|status| status.provider == provider);
    let presentation = present(look, status);
    let is_active = settings.active_provider == Some(provider);
    let chosen = view::model(settings, provider);
    // Until the provider was asked, the model it had is all there is to go by.
    let can_activate = match status {
        Some(status) => status
            .models
            .iter()
            .any(|model| Some(model.id.as_str()) == chosen),
        None => chosen.is_some(),
    };

    let ink = pct(theme.foreground, 0.8);
    let art = match provider {
        AiProvider::Codex => icons::codex(look, 16.0).color(ink),
        AiProvider::Claude => icons::claude(16.0).color(ink),
        AiProvider::Opencode => icons::opencode(look, 16.0).color(ink),
    };
    let dot = el()
        .w(8.0)
        .h(8.0)
        .radius(4.0)
        .fill(presentation.dot)
        .box_shadow(rune::Shadow {
            x: 0.0,
            y: 0.0,
            blur: 0.0,
            spread: 2.0,
            color: theme.card,
            inset: false,
        });
    let dot = if ui.data.ai.is_loading_providers() {
        pulse(dot, look.motion)
    } else {
        dot
    };
    let mut head = row()
        .items_center()
        .gap(8.0)
        .min_w(0.0)
        .child(
            row()
                .w(20.0)
                .h(20.0)
                .center()
                .child(art)
                .child(el().absolute(-2.0, -2.0).child(dot))
                .a11y_hidden(),
        )
        .child(
            text(name(provider))
                .font(font::tracking(font::medium(font::SM), -0.005))
                .color(theme.foreground)
                .truncate()
                .shrink()
                .min_w(0.0),
        );
    if let Some(version) = status.and_then(|status| status.version.as_deref()) {
        head = head.child(
            text(format!("v{version}"))
                .font(font::XS.mono())
                .color(theme.muted_foreground),
        );
    }
    let quiet_ink = pct(theme.muted_foreground, 0.8);
    let line = font::sized(13.0, 1.45);
    let part = |label: String| text(label).font(line).color(quiet_ink).wrap().shrink();
    let mut status_line = row().flex_wrap().items_center().gaps(0.0, 4.0).min_w(0.0);
    if let Some(headline) = &presentation.headline {
        status_line = status_line.child(part(headline.clone()));
        if presentation.detail.is_some() {
            status_line = status_line.child(part("·".to_owned()).a11y_hidden());
        }
    }
    status_line = status_line.children(presentation.detail.clone().map(part));

    let content = row()
        .items_start()
        .gap(12.0)
        .child(
            Radio::new(
                format!("ai-provider-{}", name(provider)),
                format!("{}, {}", name(provider), presentation.spoken()),
                is_active,
            )
            .disabled(!can_activate)
            .on_select(quiet(move |ui| {
                change(ui, |settings| settings.active_provider = Some(provider));
            }))
            .build(look)
            .mt(2.0),
        )
        .child(
            col()
                .items_stretch()
                .grow(1.0)
                .shrink()
                .flex_basis(0.0)
                .min_w(0.0)
                .gap(4.0)
                .child(head)
                .child(status_line),
        );

    let mut row = SettingsRow::default().child(content);
    row = row.action(model_menu(ui, look, (at, provider), status, chosen, layer));
    let model = usable_models(status)
        .iter()
        .find(|model| Some(model.id.as_str()) == chosen)
        .filter(|model| !model.reasoning_options.is_empty());
    if let Some(model) = model {
        let chosen = view::reasoning(settings, provider);
        row = row.action(reasoning_menu(
            ui,
            look,
            (at, provider),
            model,
            chosen,
            layer,
        ));
    }
    let row = row.build(look);
    if is_active {
        row.fill(pct(theme.muted, 0.25))
    } else {
        row
    }
}

/// The models to choose from. A provider that is not installed has none.
fn usable_models(status: Option<&AiProviderStatus>) -> &[AiModel] {
    status
        .filter(|status| status.installed)
        .map_or(&[], |status| &status.models)
}

fn model_menu(
    ui: &Ui,
    look: Look,
    (at, provider): (usize, AiProvider),
    status: Option<&AiProviderStatus>,
    chosen: Option<&str>,
    layer: &mut Vec<El>,
) -> El {
    let label = match status {
        Some(status) => status
            .models
            .iter()
            .find(|model| Some(model.id.as_str()) == chosen)
            .map(|model| model.name.as_str()),
        None => chosen,
    };
    let models = usable_models(status);
    let item = |model: &AiModel, closes: bool| -> MenuItem<Ui> {
        let is_chosen = Some(model.id.as_str()) == chosen;
        let chosen = model.clone();
        MenuItem::radio(&model.id, &model.name, is_chosen)
            .closes(closes)
            .on_select(quiet(move |ui| {
                change(ui, |settings| {
                    view::set_model(settings, provider, &chosen);
                });
            }))
    };
    let entries: Vec<Entry<Ui>> = if provider == AiProvider::Opencode {
        view::by_service(models)
            .into_iter()
            .map(|(service, models)| {
                let items = models.into_iter().map(|model| item(model, true).into());
                MenuItem::submenu(
                    format!("service-{service}"),
                    view::service_name(&service),
                    items.collect::<Vec<Entry<Ui>>>(),
                )
                .submenu_min_width(208.0)
                .into()
            })
            .collect()
    } else {
        models
            .iter()
            .map(|model| item(model, false).into())
            .collect()
    };
    let name = format!(
        "{} model, {}",
        name(provider),
        label.unwrap_or("none selected")
    );
    Menu::new(format!("ai-model-{at}"))
        .align(Align::End)
        .entries(entries)
        .build(
            look,
            value_button(look, name, label.unwrap_or("Choose model")).disabled(models.is_empty()),
            &ui.main().settings.view.ai.models[at],
            move |ui: &mut Ui| &mut ai(ui).models[at],
            layer,
        )
}

fn reasoning_menu(
    ui: &Ui,
    look: Look,
    (at, provider): (usize, AiProvider),
    model: &AiModel,
    chosen: Option<&str>,
    layer: &mut Vec<El>,
) -> El {
    let title = model.option_label.as_deref().unwrap_or("Reasoning");
    let resolved = view::resolve(chosen, &model.reasoning_options);
    let label = resolved.map_or_else(
        || format!("Choose {}", title.to_lowercase()),
        view::option_name,
    );
    let items = model.reasoning_options.iter().map(|option| {
        let id = option.id.clone();
        let mut item = MenuItem::radio(
            &option.id,
            view::option_name(option),
            resolved.is_some_and(|resolved| resolved.id == option.id),
        )
        .on_select(quiet(move |ui| {
            let id = id.clone();
            change(ui, |settings| {
                view::set_reasoning(settings, provider, Some(id));
            });
        }));
        if let Some(description) = &option.description {
            item = item.help(description);
        }
        if option.is_default {
            item = item.end(
                text("Default")
                    .font(font::XS)
                    .color(look.theme.muted_foreground),
            );
        }
        item
    });
    Menu::new(format!("ai-reasoning-{at}"))
        .width(MenuWidth::Fit)
        .group(title, items)
        .build(
            look,
            value_button(
                look,
                format!("{} {}, {label}", name(provider), title.to_lowercase()),
                &label,
            ),
            &ui.main().settings.view.ai.reasonings[at],
            move |ui: &mut Ui| &mut ai(ui).reasonings[at],
            layer,
        )
}
