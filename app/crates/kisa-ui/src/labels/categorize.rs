//! Categorize with AI: asks the chosen model which labels a conversation should have.

use crate::hotkeys::Command;
use crate::ui::Ui;
use crate::windows::WindowId;
use kisa_contracts::{AiModel, AiProvider, AiReasoningOption, AiSettings, ThreadKey};
use kisa_kit::Look;
use kisa_kit::icons::lucide::SPARKLES;
use kisa_kit::spinner::spinner;
use kisa_kit::ui::button::{Button, Size, Variant};
use kisa_kit::ui::toast::{Toast, ToastKind};
use rune::{El, Tx};

const BUTTON: &str = "conversation-categorize";

/// The model AI features use now, as far as it can be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Model {
    Loading,
    /// None is chosen, or the chosen one is not on this computer.
    Missing,
    /// `Codex · gpt-5 · Low`
    Ready(String),
}

impl Model {
    pub(crate) fn label(&self) -> &str {
        match self {
            Self::Loading => "Loading AI provider…",
            Self::Missing => "Choose an AI provider in Settings",
            Self::Ready(name) => name,
        }
    }
}

pub fn model(ui: &Ui) -> Model {
    let ai = &ui.data.ai;
    let Some(settings) = ai.settings() else {
        return if ai.is_loading_settings() {
            Model::Loading
        } else {
            Model::Missing
        };
    };
    let Some((provider, wanted, reasoning)) = chosen(settings) else {
        return Model::Missing;
    };
    if ai.providers().is_empty() && ai.is_loading_providers() {
        return Model::Loading;
    }
    let status = ai
        .providers()
        .iter()
        .find(|status| status.provider == provider && status.installed);
    let found = status.and_then(|status| status.models.iter().find(|model| model.id == wanted));
    let Some(found) = found else {
        return Model::Missing;
    };
    let name = match provider {
        AiProvider::Claude => "Claude",
        AiProvider::Codex => "Codex",
        AiProvider::Opencode => "OpenCode",
    };
    let mut label = format!("{name} · {wanted}");
    if let Some(option) = reasoning_option(found, reasoning) {
        label.push_str(" · ");
        label.push_str(&reasoning_name(option));
    }
    Model::Ready(label)
}

fn chosen(settings: &AiSettings) -> Option<(AiProvider, &str, Option<&str>)> {
    let provider = settings.active_provider?;
    let (models, efforts) = (&settings.provider_models, &settings.provider_reasoning);
    let (model, effort) = match provider {
        AiProvider::Claude => (Some(&models.claude), &efforts.claude),
        AiProvider::Codex => (Some(&models.codex), &efforts.codex),
        AiProvider::Opencode => (models.opencode.as_ref(), &efforts.opencode),
    };
    Some((provider, model?, effort.as_deref()))
}

/// The effort chosen in Settings, or the model's own default if it no longer has that one.
fn reasoning_option<'a>(model: &'a AiModel, wanted: Option<&str>) -> Option<&'a AiReasoningOption> {
    let options = &model.reasoning_options;
    options
        .iter()
        .find(|option| Some(option.id.as_str()) == wanted)
        .or_else(|| options.iter().find(|option| option.is_default))
}

fn reasoning_name(option: &AiReasoningOption) -> String {
    if let Some(label) = &option.label {
        return label.clone();
    }
    match option.id.as_str() {
        "xhigh" => "Extra High".to_owned(),
        id => id
            .split(['-', '_'])
            .filter(|part| !part.is_empty())
            .map(|part| {
                let mut letters = part.chars();
                let first = letters.next().map(|first| first.to_uppercase().to_string());
                first.unwrap_or_default() + letters.as_str()
            })
            .collect::<Vec<_>>()
            .join(" "),
    }
}

/// Whether the `ThreadCategorize` command would do something in this window.
pub fn can_categorize(ui: &Ui, win: WindowId) -> bool {
    let is_idle = ui
        .window(win)
        .is_some_and(|window| window.labels.categorizing.is_none());
    is_idle && matches!(model(ui), Model::Ready(_))
}

/// Labels a conversation. Its new labels arrive with the engine's events.
pub fn categorize(ui: &mut Ui, win: WindowId, thread: ThreadKey) {
    if !can_categorize(ui, win) {
        return;
    }
    ui.window_mut(win).labels.categorizing = Some(thread.clone());
    ui.ask(
        win,
        |service, done| service.categorize_thread(thread, done),
        move |ui, reply, tx: &mut Tx| {
            ui.window_mut(win).labels.categorizing = None;
            let toast = match reply {
                Err(error) => Toast::new(ToastKind::Error, error.message()),
                Ok(labels) => match labels.len() {
                    0 => Toast::new(ToastKind::Info, "No new labels added"),
                    1 => Toast::new(ToastKind::Success, "Added 1 label"),
                    count => Toast::new(ToastKind::Success, format!("Added {count} labels")),
                },
            };
            ui.toast(win, toast, tx);
        },
    );
}

pub(super) fn button(
    ui: &Ui,
    win: WindowId,
    look: Look,
    thread: &ThreadKey,
    layer: &mut Vec<El>,
) -> El {
    let model = model(ui);
    let is_running = ui
        .window(win)
        .is_some_and(|window| window.labels.categorizing.is_some());
    let (name, words) = match &model {
        Model::Ready(_) if is_running => ("Categorize with AI".to_owned(), "Categorizing…".into()),
        Model::Ready(label) => (
            "Categorize with AI".to_owned(),
            format!("Categorize with AI · {label}"),
        ),
        other => (
            format!("Categorize with AI unavailable: {}", other.label()),
            other.label().to_owned(),
        ),
    };
    let is_enabled = can_categorize(ui, win);
    let thread = thread.clone();
    let button = Button::new(BUTTON)
        .variant(Variant::Ai)
        .size(Size::IconSm)
        .corners([12.0; 4])
        .name(name)
        .disabled(!is_enabled)
        .working(is_running)
        .focusable_when_disabled()
        .on_press(move |ui: &mut Ui, _: &mut Tx| categorize(ui, win, thread.clone()));
    let button = if is_running {
        button.start(spinner(look, 12.0).color(look.theme.foreground))
    } else {
        button.icon(&SPARKLES)
    };
    crate::shell::tip::conversation_tip(
        ui,
        win,
        look,
        layer,
        BUTTON,
        button.build(look),
        &words,
        is_enabled.then_some(Command::ThreadCategorize),
    )
}
