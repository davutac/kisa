//! What a provider's status says, and the names of its models and options.

use kisa_contracts::{
    AiAuthentication, AiModel, AiProvider, AiProviderStatus, AiReasoningOption, AiSettings,
};
use kisa_kit::Look;
use kisa_kit::theme::{amber_500, emerald_500, pct};
use rune::Color;

/// In the order of the page.
pub(super) const PROVIDERS: [AiProvider; 3] =
    [AiProvider::Codex, AiProvider::Claude, AiProvider::Opencode];

pub(super) fn name(provider: AiProvider) -> &'static str {
    match provider {
        AiProvider::Codex => "Codex",
        AiProvider::Claude => "Claude",
        AiProvider::Opencode => "OpenCode",
    }
}

/// The line under a provider's name, and its dot.
pub(super) struct Presentation {
    pub headline: Option<String>,
    pub detail: Option<String>,
    pub dot: Color,
}

impl Presentation {
    pub fn spoken(&self) -> String {
        let parts: Vec<&str> = [&self.headline, &self.detail]
            .into_iter()
            .filter_map(Option::as_deref)
            .collect();
        parts.join(" · ")
    }
}

pub(super) fn present(look: Look, status: Option<&AiProviderStatus>) -> Presentation {
    let ready = emerald_500();
    let attention = amber_500();
    let Some(status) = status else {
        return Presentation {
            headline: Some("Checking provider status".to_owned()),
            detail: None,
            dot: pct(look.theme.muted_foreground, 0.4),
        };
    };
    let or = |text: &str| Some(status.error.clone().unwrap_or_else(|| text.to_owned()));
    let or_message = |text: &str| or(status.message.as_deref().unwrap_or(text));
    if !status.installed {
        return Presentation {
            headline: Some("Not found".to_owned()),
            detail: or("CLI not detected on PATH."),
            dot: look.theme.destructive,
        };
    }
    match status.authentication {
        AiAuthentication::Authenticated => {
            let known: Vec<&str> = [&status.auth_label, &status.message]
                .into_iter()
                .filter_map(|text| text.as_deref().filter(|text| !text.is_empty()))
                .collect();
            Presentation {
                headline: Some(match status.auth_email.as_deref() {
                    Some(email) if !email.is_empty() => format!("Authenticated as {email}"),
                    _ => "Authenticated".to_owned(),
                }),
                detail: status
                    .error
                    .clone()
                    .or_else(|| (!known.is_empty()).then(|| known.join(" · "))),
                dot: ready,
            }
        }
        AiAuthentication::Unauthenticated => Presentation {
            headline: Some("Not authenticated".to_owned()),
            detail: or("Sign in with the provider CLI to use it."),
            dot: attention,
        },
        AiAuthentication::Unknown if !status.models.is_empty() => Presentation {
            headline: None,
            detail: or_message("Installed and ready, but authentication could not be verified."),
            dot: ready,
        },
        AiAuthentication::Unknown => Presentation {
            headline: Some("Needs attention".to_owned()),
            detail: or_message("The provider status could not be verified."),
            dot: attention,
        },
    }
}

pub(super) fn model(settings: &AiSettings, provider: AiProvider) -> Option<&str> {
    let models = &settings.provider_models;
    match provider {
        AiProvider::Codex => Some(&models.codex),
        AiProvider::Claude => Some(&models.claude),
        AiProvider::Opencode => models.opencode.as_deref(),
    }
}

pub(super) fn reasoning(settings: &AiSettings, provider: AiProvider) -> Option<&str> {
    let reasoning = &settings.provider_reasoning;
    match provider {
        AiProvider::Codex => reasoning.codex.as_deref(),
        AiProvider::Claude => reasoning.claude.as_deref(),
        AiProvider::Opencode => reasoning.opencode.as_deref(),
    }
}

pub(super) fn set_reasoning(
    settings: &mut AiSettings,
    provider: AiProvider,
    reasoning: Option<String>,
) {
    let all = &mut settings.provider_reasoning;
    match provider {
        AiProvider::Codex => all.codex = reasoning,
        AiProvider::Claude => all.claude = reasoning,
        AiProvider::Opencode => all.opencode = reasoning,
    }
}

/// Chooses a model, and keeps the effort if the model offers it.
pub(super) fn set_model(settings: &mut AiSettings, provider: AiProvider, model: &AiModel) {
    let kept = resolve(reasoning(settings, provider), &model.reasoning_options)
        .map(|option| option.id.clone());
    let models = &mut settings.provider_models;
    match provider {
        AiProvider::Codex => models.codex = model.id.clone(),
        AiProvider::Claude => models.claude = model.id.clone(),
        AiProvider::Opencode => models.opencode = Some(model.id.clone()),
    }
    set_reasoning(settings, provider, kept);
}

/// The chosen effort if the model has it, else the model's own default.
pub(super) fn resolve<'a>(
    chosen: Option<&str>,
    options: &'a [AiReasoningOption],
) -> Option<&'a AiReasoningOption> {
    options
        .iter()
        .find(|option| Some(option.id.as_str()) == chosen)
        .or_else(|| options.iter().find(|option| option.is_default))
}

pub(super) fn option_name(option: &AiReasoningOption) -> String {
    if let Some(label) = &option.label {
        return label.clone();
    }
    match option.id.as_str() {
        "xhigh" => "Extra High".to_owned(),
        id => in_words(id),
    }
}

/// OpenCode names a model by the service it comes from: `anthropic/claude-…`. The models by that,
/// in the order they come.
pub(super) fn by_service(models: &[AiModel]) -> Vec<(String, Vec<&AiModel>)> {
    let mut services: Vec<(String, Vec<&AiModel>)> = Vec::new();
    for model in models {
        let service = match model.id.split_once('/') {
            Some((service, _)) if !service.is_empty() => service,
            _ => "",
        };
        match services.iter_mut().find(|(id, _)| id == service) {
            Some((_, models)) => models.push(model),
            None => services.push((service.to_owned(), vec![model])),
        }
    }
    services
}

pub(super) fn service_name(service: &str) -> String {
    match service.to_lowercase().as_str() {
        "" => "Other",
        "anthropic" => "Anthropic",
        "azure" => "Azure",
        "github" => "GitHub",
        "github-copilot" => "GitHub Copilot",
        "google" => "Google",
        "openai" => "OpenAI",
        "opencode" => "OpenCode",
        "openrouter" => "OpenRouter",
        _ => return in_words(service),
    }
    .to_owned()
}

/// "some-id" as "Some Id".
fn in_words(id: &str) -> String {
    let words: Vec<String> = id
        .split(['-', '_'])
        .filter(|word| !word.is_empty())
        .map(|word| {
            let mut letters = word.chars();
            letters.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(letters).collect()
            })
        })
        .collect();
    words.join(" ")
}
