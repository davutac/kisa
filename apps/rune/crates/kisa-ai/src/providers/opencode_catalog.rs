//! Which models OpenCode can use now.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use kisa_contracts::{
    AiAuthentication, AiModel, AiProvider, AiProviderStatus, AiReasoningOption, Reply,
};
use kisa_net::{HttpRequest, LoopbackStream};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tempfile::TempDir;
use tokio::time::timeout;

use super::opencode_service::{Service, is_supported};
use super::{PROBE_TIMEOUT, Providers, not_installed, temporary_folder};
use crate::process::Tools;

const NOT_LOADED: &str = "OpenCode could not load its model catalog";
const EVICT_TIMEOUT: Duration = Duration::from_secs(5);
/// The catalogue of every model of every provider, with its prices and limits.
const MAX_CATALOG_BYTES: usize = 32 * 1024 * 1024;
const MAX_EVENT_BYTES: usize = 16 * 1024 * 1024;

impl Providers {
    pub(super) async fn opencode_status(&self) -> AiProviderStatus {
        let Some(version) = self.version_of("opencode").await else {
            return not_installed(
                AiProvider::Opencode,
                "OpenCode CLI is not installed or could not be started",
            );
        };
        let models = if is_supported(version.as_deref()) {
            self.opencode_models().await
        } else {
            Err(
                "OpenCode 2.2 or later is required. Update OpenCode, then refresh providers."
                    .into(),
            )
        };
        let status = AiProviderStatus {
            auth_email: None,
            auth_label: None,
            authentication: AiAuthentication::Unknown,
            error: None,
            installed: true,
            message: None,
            models: Vec::new(),
            provider: AiProvider::Opencode,
            version,
        };

        let models = match models {
            Ok(models) => models,
            Err(error) => {
                return AiProviderStatus {
                    error: Some(error.message().to_owned()),
                    ..status
                };
            }
        };
        let connected = models
            .iter()
            .filter_map(|model| model.id.split('/').next())
            .collect::<HashSet<_>>()
            .len();

        if connected == 0 {
            return AiProviderStatus {
                message: Some(
                    "OpenCode is available, but it did not report any connected upstream providers."
                        .into(),
                ),
                ..status
            };
        }

        let plural = if connected == 1 { "" } else { "s" };
        AiProviderStatus {
            auth_label: Some("opencode".into()),
            authentication: AiAuthentication::Authenticated,
            message: Some(format!(
                "{connected} upstream provider{plural} connected through OpenCode."
            )),
            models,
            ..status
        }
    }

    /// Asks from an empty folder, so that no project's settings apply.
    async fn opencode_models(&self) -> Reply<Vec<AiModel>> {
        let service = self.connect_opencode().await?;
        let location = Location {
            folder: temporary_folder()?,
            service,
            tools: self.tools.clone(),
        };
        let (models, providers) = timeout(PROBE_TIMEOUT, async {
            location.wait_for_plugins().await.ok_or(NOT_LOADED)?;
            tokio::try_join!(location.list("api/model"), location.list("api/provider"))
        })
        .await
        .map_err(|_| "OpenCode model discovery timed out")??;

        available_models(models, providers)
            .ok_or_else(|| "OpenCode returned an invalid model catalog".into())
    }
}

/// An empty temporary folder that the service has opened. When it is dropped the service is told
/// to forget it, and only then is the folder deleted.
struct Location {
    folder: Arc<TempDir>,
    service: Service,
    tools: Tools,
}

impl Location {
    /// Returns once the service has loaded its plugins for the folder, which add models. Listens
    /// before it opens the folder, so that the news cannot come too early.
    async fn wait_for_plugins(&self) -> Option<()> {
        let request = HttpRequest::get(self.service.url("api/event").as_str());
        let stream = self
            .service
            .client
            .open(&self.service.authorize(request))
            .await
            .ok()
            .filter(|stream| stream.status() == 200)?;
        let mut events = Events {
            stream,
            unread: Vec::new(),
        };
        let mut opened: Option<Value> = None;

        loop {
            let event = events.next().await?;

            if opened.is_none() && event["type"] == "server.connected" {
                let mut location: Value = self.get("api/location").await?;
                opened = Some(location["directory"].take()).filter(Value::is_string);
                opened.as_ref()?;
            } else if event["type"] == "plugin.updated"
                && opened.as_ref() == Some(&event["location"]["directory"])
            {
                return Some(());
            }
        }
    }

    async fn list(&self, path: &str) -> Result<Vec<Value>, &'static str> {
        let listing: Listing = self.get(path).await.ok_or(NOT_LOADED)?;
        Ok(listing.data)
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> Option<T> {
        let request = HttpRequest::get(&self.url(path)?).max_bytes(MAX_CATALOG_BYTES);
        let answer = self
            .service
            .client
            .send(&self.service.authorize(request))
            .await
            .ok()?;
        (answer.status == 200).then(|| answer.json())?
    }

    /// The address of a request about this folder.
    fn url(&self, path: &str) -> Option<String> {
        let mut url = self.service.url(path);
        url.query_pairs_mut()
            .append_pair("location[directory]", self.folder.path().to_str()?);
        Some(url.into())
    }
}

impl Drop for Location {
    fn drop(&mut self) {
        let Some(url) = self.url("api/debug/location") else {
            return;
        };
        let request = self
            .service
            .authorize(HttpRequest::delete(&url).timeout(EVICT_TIMEOUT));
        let (service, folder) = (self.service.clone(), self.folder.clone());

        self.tools.in_background(async move {
            // The service forgets unused folders by itself, only later.
            let _ = service.client.send(&request).await;
            drop(folder);
        });
    }
}

#[derive(Deserialize)]
struct Listing {
    data: Vec<Value>,
}

/// The service's events (`text/event-stream`), each of which is JSON.
struct Events {
    stream: LoopbackStream,
    unread: Vec<u8>,
}

impl Events {
    /// `None` when the stream ends or is not understood.
    async fn next(&mut self) -> Option<Value> {
        loop {
            while let Some(block) = self.take_block() {
                let data: Vec<&str> = block
                    .lines()
                    .filter_map(|line| line.strip_prefix("data:"))
                    .map(str::trim_start)
                    .collect();
                if data.iter().any(|line| !line.is_empty()) {
                    return serde_json::from_str(&data.join("\n")).ok();
                }
            }

            if self.unread.len() > MAX_EVENT_BYTES {
                return None;
            }
            self.unread.extend(self.stream.next().await.ok()??);
        }
    }

    /// Takes what is before the next empty line.
    fn take_block(&mut self) -> Option<String> {
        let ends = [b"\n\n".as_slice(), b"\r\n\r\n"];
        let (start, length) = ends
            .iter()
            .filter_map(|end| {
                let start = self
                    .unread
                    .windows(end.len())
                    .position(|bytes| bytes == *end)?;
                Some((start, end.len()))
            })
            .min()?;
        let block: Vec<u8> = self.unread.drain(..start + length).collect();
        Some(String::from_utf8_lossy(&block).into_owned())
    }
}

#[derive(Deserialize)]
struct UpstreamProvider {
    activation: Activation,
    id: String,
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Activation {
    Auto,
    Enabled,
    Disabled,
}

#[derive(Deserialize)]
struct UpstreamModel {
    enabled: bool,
    id: String,
    name: String,
    #[serde(rename = "providerID")]
    provider_id: String,
    variants: Vec<Variant>,
}

#[derive(Deserialize)]
struct Variant {
    id: String,
}

/// The enabled models of the providers that are not switched off; `None` when anything in either
/// list is not as expected.
fn available_models(models: Vec<Value>, providers: Vec<Value>) -> Option<Vec<AiModel>> {
    let models: Vec<UpstreamModel> = parse_all(models)?;
    let providers: Vec<UpstreamProvider> = parse_all(providers)?;
    let has_empty_id = providers.iter().any(|provider| provider.id.is_empty())
        || models.iter().any(|model| {
            model.id.is_empty()
                || model.provider_id.is_empty()
                || model.variants.iter().any(|variant| variant.id.is_empty())
        });
    if has_empty_id {
        return None;
    }

    let providers: HashSet<String> = providers
        .into_iter()
        .filter(|provider| provider.activation != Activation::Disabled)
        .map(|provider| provider.id)
        .collect();
    let mut seen = HashSet::new();

    Some(
        models
            .into_iter()
            .filter(|model| model.enabled && providers.contains(&model.provider_id))
            .map(AiModel::from)
            .filter(|model| seen.insert(model.id.clone()))
            .collect(),
    )
}

fn parse_all<T: DeserializeOwned>(rows: Vec<Value>) -> Option<Vec<T>> {
    rows.into_iter()
        .map(|row| serde_json::from_value(row).ok())
        .collect()
}

impl From<UpstreamModel> for AiModel {
    fn from(model: UpstreamModel) -> Self {
        let mut variants: Vec<String> = Vec::new();
        for variant in model.variants {
            if !variants.contains(&variant.id) {
                variants.push(variant.id);
            }
        }
        let default = default_variant(&model.provider_id, &variants).map(str::to_owned);
        let id = format!("{}/{}", model.provider_id, model.id);

        Self {
            is_default: false,
            name: match model.name.trim() {
                "" => id.clone(),
                name => name.to_owned(),
            },
            id,
            option_label: Some("Variant".into()),
            reasoning_options: variants
                .into_iter()
                .map(|variant| AiReasoningOption {
                    description: None,
                    is_default: default.as_ref() == Some(&variant),
                    id: variant,
                    label: None,
                })
                .collect(),
        }
    }
}

/// OpenCode does not say which variant it uses unless told, so this is what its providers do.
fn default_variant<'a>(provider_id: &str, variants: &'a [String]) -> Option<&'a str> {
    if let [only] = variants {
        return Some(only);
    }
    let preferred: &[&str] = match provider_id {
        "openai" | "opencode" => &["medium", "high"],
        "anthropic" => &["high"],
        id if id.starts_with("google") => &["high"],
        _ => &[],
    };

    preferred.iter().find_map(|preferred| {
        variants
            .iter()
            .find(|variant| variant == preferred)
            .map(String::as_str)
    })
}
