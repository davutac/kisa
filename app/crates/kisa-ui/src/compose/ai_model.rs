//! Which AI model writes, and what its buttons call it.

use crate::data::ai::Ai;
use kisa_contracts::{
    AiModelSelection, AiProvider, AiProviderStatus, AiReasoningOption, AiSettings,
};

/// The configured model, if its program is installed and still has it.
pub(crate) fn selection(ai: &Ai) -> Option<AiModelSelection> {
    let configured = configured(ai.settings()?)?;
    available(configured, ai.providers())
}

fn configured(settings: &AiSettings) -> Option<AiModelSelection> {
    let provider = settings.active_provider?;
    let models = &settings.provider_models;
    let reasoning = &settings.provider_reasoning;
    let (model, reasoning) = match provider {
        AiProvider::Claude => (Some(models.claude.clone()), &reasoning.claude),
        AiProvider::Codex => (Some(models.codex.clone()), &reasoning.codex),
        AiProvider::Opencode => (models.opencode.clone(), &reasoning.opencode),
    };
    Some(AiModelSelection {
        model: model?,
        provider,
        reasoning: reasoning.clone(),
    })
}

fn available(
    configured: AiModelSelection,
    providers: &[AiProviderStatus],
) -> Option<AiModelSelection> {
    let status = providers
        .iter()
        .find(|status| status.provider == configured.provider && status.installed)?;
    let model = status
        .models
        .iter()
        .find(|model| model.id == configured.model)?;
    let options = &model.reasoning_options;
    let reasoning = options
        .iter()
        .find(|option| Some(&option.id) == configured.reasoning.as_ref())
        .or_else(|| options.iter().find(|option| option.is_default))
        .map(|option| option.id.clone());
    Some(AiModelSelection {
        reasoning,
        ..configured
    })
}

/// "Claude · claude-sonnet-5 · High", or why there is none.
pub(crate) fn label(ai: &Ai) -> String {
    let configured = ai.settings().and_then(configured);
    let is_loading = match ai.settings() {
        None => ai.is_loading_settings(),
        Some(_) => configured.is_some() && ai.providers().is_empty() && ai.is_loading_providers(),
    };
    if is_loading {
        return "Loading AI provider…".to_owned();
    }
    let Some(selection) = selection(ai) else {
        return "Choose an AI provider in Settings".to_owned();
    };
    let provider = match selection.provider {
        AiProvider::Claude => "Claude",
        AiProvider::Codex => "Codex",
        AiProvider::Opencode => "OpenCode",
    };
    let mut parts = vec![provider.to_owned(), selection.model.clone()];
    if let Some(reasoning) = &selection.reasoning {
        let option = ai
            .providers()
            .iter()
            .filter(|status| status.provider == selection.provider)
            .flat_map(|status| &status.models)
            .filter(|model| model.id == selection.model)
            .flat_map(|model| &model.reasoning_options)
            .find(|option| option.id == *reasoning);
        parts.push(reasoning_name(reasoning, option));
    }
    parts.join(" · ")
}

fn reasoning_name(id: &str, option: Option<&AiReasoningOption>) -> String {
    if let Some(label) = option.and_then(|option| option.label.clone()) {
        return label;
    }
    if id == "xhigh" {
        return "Extra High".to_owned();
    }
    let capitalized = |part: &str| {
        let mut letters = part.chars();
        letters
            .next()
            .map(|first| first.to_uppercase().chain(letters).collect::<String>())
    };
    id.split(['-', '_'])
        .filter_map(capitalized)
        .collect::<Vec<_>>()
        .join(" ")
}
