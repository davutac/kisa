//! The app bundle on macOS.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use rune_update::config::UpdaterConfig;
use rune_update::engine::UpdateEngine;
use rune_update::hooks::DefaultHooks;
use rune_update::macos::supervisor::{SupervisorOptions, run_if_asked_with};
use rune_update::macos::{MacPlatform, MacUpdateConfig};
use rune_update::platform::Platform;
use rune_update::trust::{MacTeamPolicy, TrustPolicy};

use super::{Errand, Release};

/// Whoever signs Kisa. An app signed by anyone else is never installed.
const TEAM: &str = "8J3SWN4QH4";

/// Longer than the app may take to close, which finishes sending first.
const TO_CLOSE: Duration = Duration::from_secs(60);
/// macOS checks a new app before it runs, and may ask the user about the keychain. A new version
/// that crashes is noticed at once, whatever this is.
const TO_START: Duration = Duration::from_secs(120);

/// An update runs the new version twice before the user sees it: to put it in place, and right after
/// the download so that macOS has checked it by then. Both end in here.
pub(super) fn run_errand(_: Release) -> Option<Errand> {
    run_if_asked_with(
        || None,
        SupervisorOptions {
            exit_wait_timeout: TO_CLOSE,
            main_timeout: TO_START,
            first_frame_timeout: TO_START,
            ..SupervisorOptions::default()
        },
    );

    None
}

pub(super) fn trust() -> TrustPolicy {
    TrustPolicy {
        mac_team: MacTeamPolicy::TeamId(TEAM.to_owned()),
        ..TrustPolicy::default()
    }
}

pub(super) fn platform(
    app: &Path,
    config: UpdaterConfig,
    engine: Arc<UpdateEngine>,
    release: Release,
) -> Option<Arc<dyn Platform>> {
    let platform = MacPlatform::with_engine(
        app,
        config,
        MacUpdateConfig {
            skip_gatekeeper: !release.is_notarized,
            ..MacUpdateConfig::default()
        },
        engine,
        Arc::new(DefaultHooks),
    )?;

    Some(Arc::new(platform))
}

pub(super) fn updates_folder(bundle_id: &str) -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from)?;

    Some(home.join("Library/Caches").join(bundle_id).join("Updates"))
}
