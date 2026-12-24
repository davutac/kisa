//! OpenCode's background service: an HTTP server on this computer that the user's OpenCode
//! programs share. Kisa may start it but never stops it.

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use kisa_contracts::{Reply, UserError};
use kisa_net::{HttpRequest, LoopbackClient};
use serde::Deserialize;
use url::Url;

use super::{PROBE_TIMEOUT, Providers};
use crate::environment::Variables;
use crate::process::ToolCommand;

const NOT_CONNECTED: &str = "Could not connect to the OpenCode 2.2+ service";
const DISCOVERY_TIMEOUT: Duration = Duration::from_secs(2);

/// Where the service is and how to be let in.
#[derive(Clone)]
pub(super) struct Service {
    pub client: LoopbackClient,
    /// Ends with a slash.
    base: Url,
    /// Holds the service's password, so there is no `Debug`.
    authorization: Option<String>,
}

impl Service {
    /// The address of a path that has no leading slash.
    pub fn url(&self, path: &str) -> Url {
        self.base.join(path).expect("a fixed path is a valid URL")
    }

    pub fn authorize(&self, request: HttpRequest) -> HttpRequest {
        match &self.authorization {
            Some(authorization) => request.header("authorization", authorization),
            None => request,
        }
    }
}

/// What the running service wrote about itself.
#[derive(Deserialize)]
struct Registration {
    password: Option<String>,
    pid: u32,
    url: String,
    version: Option<String>,
}

#[derive(Deserialize)]
struct ServiceInfo {
    pid: u32,
    version: String,
}

/// Generating text without a session came with OpenCode 2.2. Another major version may have
/// changed it.
pub(super) fn is_supported(version: Option<&str>) -> bool {
    let mut parts = version.unwrap_or_default().split('.');

    parts.next() == Some("2")
        && parts
            .next()
            .and_then(|minor| minor.parse::<u64>().ok())
            .is_some_and(|minor| minor >= 2)
        && parts.next().is_some()
}

impl Providers {
    pub(super) async fn connect_opencode(&self) -> Reply<Service> {
        let client = LoopbackClient::new().map_err(|_| NOT_CONNECTED)?;

        if let Some(service) = self.discover(&client).await {
            return Ok(service);
        }

        let version = self.version_of("opencode").await.flatten();
        if !is_supported(version.as_deref()) {
            return Err(
                "OpenCode 2.2 or later is required. Install or update OpenCode, then refresh providers."
                    .into(),
            );
        }

        // The service is meant to outlive this command and Kisa.
        let start =
            ToolCommand::new("opencode", ["service", "start"], PROBE_TIMEOUT).leaving_children();
        self.probe(start)
            .await
            .ok_or(UserError::from("Could not start the OpenCode 2.2+ service"))?;

        self.discover(&client)
            .await
            .ok_or_else(|| NOT_CONNECTED.into())
    }

    /// Finds a running service of a version Kisa can use. The process that answers must be the
    /// one that registered: the file may be stale and its port someone else's by now. The client
    /// goes nowhere but to this computer, whatever address the file names.
    async fn discover(&self, client: &LoopbackClient) -> Option<Service> {
        let file = registration_file(self.tools.variables().await)?;
        let registration: Registration = serde_json::from_slice(&fs::read(file).ok()?).ok()?;

        let mut base = Url::parse(&registration.url).ok()?;
        let info = base.join("/api/info").ok()?;
        if !base.path().ends_with('/') {
            base.set_path(&format!("{}/", base.path()));
        }
        let service = Service {
            client: client.clone(),
            base,
            authorization: registration.password.map(|password| {
                format!("Basic {}", STANDARD.encode(format!("opencode:{password}")))
            }),
        };

        let request = service.authorize(HttpRequest::get(info.as_str()).timeout(DISCOVERY_TIMEOUT));
        let answer = client.send(&request).await.ok()?;
        if !answer.is_success() {
            return None;
        }
        let info: ServiceInfo = answer.json()?;
        let is_registered = info.pid == registration.pid
            && registration
                .version
                .is_none_or(|version| version == info.version);

        (is_registered && is_supported(Some(&info.version))).then_some(service)
    }
}

fn registration_file(variables: &Variables) -> Option<PathBuf> {
    let state = match variables.get("XDG_STATE_HOME") {
        Some(state) => PathBuf::from(state),
        None => PathBuf::from(variables.get("HOME")?).join(".local/state"),
    };
    Some(state.join("opencode/service.json"))
}
