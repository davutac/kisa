//! The Claude models Kisa knows. Claude Code reports moving aliases such as `opus` rather than a
//! list of models, so the list is kept here and only added to from what it reports.

use std::collections::HashSet;

use kisa_contracts::{AiModel, AiProviderModels, AiReasoningOption};
use serde::Deserialize;

const EFFORTS: &[&str] = &["low", "medium", "high", "max"];
const EFFORTS_WITH_XHIGH: &[&str] = &["low", "medium", "high", "xhigh", "max"];

/// The one model whose option turns thinking on and off.
const HAIKU: &str = "claude-haiku-4-5";

/// A reasoning choice that sends no effort, so Claude Code picks.
const PROVIDER_DEFAULT: &str = "default";

type Version = (u32, u32, u32);

struct KnownModel {
    id: &'static str,
    name: &'static str,
    efforts: &'static [&'static str],
    default_effort: &'static str,
    /// The first Claude Code that has it, when older ones are still around.
    since: Option<Version>,
}

const fn model(
    id: &'static str,
    name: &'static str,
    efforts: &'static [&'static str],
    default_effort: &'static str,
    since: Option<Version>,
) -> KnownModel {
    KnownModel {
        id,
        name,
        efforts,
        default_effort,
        since,
    }
}

#[rustfmt::skip]
const MODELS: &[KnownModel] = &[
    model("claude-fable-5-1", "Fable 5.1", EFFORTS_WITH_XHIGH, "high", Some((2, 1, 257))),
    model("claude-fable-5", "Fable 5", EFFORTS_WITH_XHIGH, "high", Some((2, 1, 169))),
    model("claude-opus-5-5", "Opus 5.5", EFFORTS_WITH_XHIGH, "medium", Some((2, 1, 280))),
    model("claude-opus-5", "Opus 5", EFFORTS_WITH_XHIGH, "high", Some((2, 1, 219))),
    model("claude-sonnet-5", "Sonnet 5", EFFORTS_WITH_XHIGH, "high", None),
    model("claude-opus-4-8", "Opus 4.8", EFFORTS_WITH_XHIGH, "high", Some((2, 1, 154))),
    model("claude-opus-4-7", "Opus 4.7", EFFORTS_WITH_XHIGH, "xhigh", Some((2, 1, 111))),
    model("claude-opus-4-6", "Opus 4.6", EFFORTS, "high", None),
    model("claude-opus-4-5", "Opus 4.5", EFFORTS, "high", None),
    model("claude-sonnet-4-6", "Sonnet 4.6", EFFORTS, "high", None),
    model(HAIKU, "Haiku 4.5", &[], "", None),
];

impl KnownModel {
    fn is_in(&self, installed: Option<Version>) -> bool {
        self.since
            .is_none_or(|since| installed.is_some_and(|installed| installed >= since))
    }

    fn to_model(&self) -> AiModel {
        let (option_label, reasoning_options) = if self.id == HAIKU {
            (
                Some("Thinking".to_owned()),
                vec![
                    option("disabled", true, Some("Off")),
                    option("enabled", false, Some("On")),
                ],
            )
        } else {
            let options = self
                .efforts
                .iter()
                .map(|effort| option(effort, *effort == self.default_effort, None));
            (None, options.collect())
        };

        AiModel {
            id: self.id.to_owned(),
            is_default: self.id == AiProviderModels::default().claude,
            name: self.name.to_owned(),
            option_label,
            reasoning_options,
        }
    }
}

fn option(id: &str, is_default: bool, label: Option<&str>) -> AiReasoningOption {
    AiReasoningOption {
        description: None,
        id: id.to_owned(),
        is_default,
        label: label.map(str::to_owned),
    }
}

fn parse_version(version: &str) -> Option<Version> {
    let mut parts = version.split('.').map(|part| part.parse().ok());
    Some((parts.next()??, parts.next()??, parts.next()??))
}

/// The known models the installed Claude Code can use.
pub(super) fn known_models(installed: Option<&str>) -> Vec<AiModel> {
    let installed = installed.and_then(parse_version);

    MODELS
        .iter()
        .filter(|model| model.is_in(installed))
        .map(KnownModel::to_model)
        .collect()
}

/// Names the first model in the list that a newer Claude Code would add.
pub(super) fn upgrade_message(installed: Option<&str>) -> Option<String> {
    let installed = installed.and_then(parse_version);

    MODELS
        .iter()
        .filter(|model| !model.is_in(installed))
        .find_map(|model| Some((model.name, model.since?)))
        .map(|(name, (major, minor, patch))| {
            format!("Upgrade Claude Code to v{major}.{minor}.{patch} or newer to access {name}.")
        })
}

/// A row of the list Claude Code reports.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ReportedModel {
    value: String,
    display_name: String,
    resolved_model: Option<String>,
    supports_effort: Option<bool>,
    supported_effort_levels: Option<Vec<String>>,
}

/// The reported models that are not known: newer than this list, or added by an account or a
/// gateway. A row is known if its id or the model it stands for is.
pub(super) fn additional_models(reported: Vec<ReportedModel>) -> Vec<AiModel> {
    let mut known: HashSet<String> = MODELS.iter().map(|model| model.id.to_owned()).collect();
    let mut models = Vec::new();

    for row in reported {
        let id = row.value.trim();

        // `default` points at Claude Code's own choice, which is not a model.
        if id.is_empty() || id == PROVIDER_DEFAULT {
            continue;
        }

        let names: Vec<String> = [id, row.resolved_model.as_deref().unwrap_or_default()]
            .into_iter()
            .map(|name| without_context_window(name).to_lowercase())
            .filter(|name| !name.is_empty())
            .collect();

        if names.iter().any(|name| known.contains(name)) {
            continue;
        }
        known.extend(names);

        let efforts = row
            .supported_effort_levels
            .filter(|_| row.supports_effort == Some(true))
            .unwrap_or_default();
        let mut reasoning_options = Vec::new();
        if !efforts.is_empty() {
            reasoning_options.push(option(PROVIDER_DEFAULT, true, Some("Default")));
            reasoning_options.extend(
                efforts
                    .iter()
                    .map(|effort| option(effort, false, effort_label(effort))),
            );
        }

        let name = match row.display_name.trim() {
            "" => id,
            name => name,
        };
        models.push(AiModel {
            id: id.to_owned(),
            is_default: false,
            name: name.to_owned(),
            option_label: None,
            reasoning_options,
        });
    }

    models
}

/// `claude-opus-5-5[1m]` is `claude-opus-5-5` with a larger context window.
fn without_context_window(name: &str) -> &str {
    let model = name.strip_suffix(']').and_then(|rest| {
        let window = rest.rfind(']').map_or(0, |end| end + 1);
        rest[window..]
            .find('[')
            .map(|start| &rest[..window + start])
    });
    model.unwrap_or(name).trim()
}

fn effort_label(effort: &str) -> Option<&'static str> {
    Some(match effort {
        "low" => "Low",
        "medium" => "Medium",
        "high" => "High",
        "xhigh" => "Extra High",
        "max" => "Max",
        _ => return None,
    })
}

/// The arguments for a reasoning choice, which may have been made for another model.
pub(super) fn reasoning_args(reasoning: Option<&str>, model: &str) -> Vec<String> {
    let Some(reasoning) = reasoning.filter(|reasoning| *reasoning != PROVIDER_DEFAULT) else {
        return Vec::new();
    };

    if model == HAIKU {
        let is_on = match reasoning {
            "enabled" => true,
            "disabled" => false,
            _ => return Vec::new(),
        };
        let settings = format!(r#"{{"alwaysThinkingEnabled":{is_on}}}"#);
        return vec!["--settings".to_owned(), settings];
    }

    vec![
        "--effort".to_owned(),
        accepted_effort(reasoning, model).to_owned(),
    ]
}

fn accepted_effort<'a>(effort: &'a str, model: &str) -> &'a str {
    // Reported models list only the efforts Claude Code accepts for them.
    if !MODELS.iter().any(|known| known.id == model) {
        return effort;
    }

    match effort {
        // Opus 4.7 is absent here although it is listed with xhigh, as in the TypeScript app.
        "xhigh"
            if !matches!(
                model,
                "claude-fable-5-1"
                    | "claude-fable-5"
                    | "claude-opus-5-5"
                    | "claude-opus-5"
                    | "claude-opus-4-8"
                    | "claude-sonnet-5"
            ) =>
        {
            "max"
        }
        "max" if model == "claude-sonnet-4-6" => "high",
        effort => effort,
    }
}
