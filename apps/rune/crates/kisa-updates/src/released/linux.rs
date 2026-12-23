//! The AppImage on Linux. A copy installed from a package belongs to the package manager, and only
//! learns of a new version.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rune_update::apply::{ApplyHostConfig, run_if_asked_with};
use rune_update::config::UpdaterConfig;
use rune_update::engine::UpdateEngine;
use rune_update::hooks::DefaultHooks;
use rune_update::linux::{Linux, LinuxUpdateConfig};
use rune_update::platform::Platform;
use rune_update::trust::TrustPolicy;

use super::{Errand, NAME, Release, folder};

/// What the Electron app sets when it installs an update as it quits: the new version is to put
/// itself on the desktop, and then not open. There is nothing to put there.
const ONLY_INSTALLED: &str = "APPIMAGE_EXIT_AFTER_INSTALL";

pub(super) fn run_errand(release: Release) -> Option<Errand> {
    if std::env::var_os(ONLY_INSTALLED).is_some() {
        return Some(Errand::Done);
    }

    if let Some(config) = super::config(release) {
        run_if_asked_with(ApplyHostConfig::new(|| None).with_linux(move || linux(&config)));
    }

    None
}

fn linux(config: &UpdaterConfig) -> LinuxUpdateConfig {
    LinuxUpdateConfig {
        appimage_inner_bin: Some(NAME.to_owned()),
        ..LinuxUpdateConfig::from_updater(config)
    }
}

pub(super) fn trust() -> TrustPolicy {
    TrustPolicy::default()
}

pub(super) fn platform(
    app: &Path,
    config: UpdaterConfig,
    engine: Arc<UpdateEngine>,
    _: Release,
) -> Option<Arc<dyn Platform>> {
    let platform = Linux::with_engine(app, linux(&config), engine, Arc::new(DefaultHooks))?;

    Some(Arc::new(platform))
}

pub(super) fn updates_folder(bundle_id: &str) -> Option<PathBuf> {
    let caches = folder("XDG_CACHE_HOME").or_else(|| Some(folder("HOME")?.join(".cache")))?;

    Some(caches.join(bundle_id).join("updates"))
}
