//! The app as its setup file installs it on Windows, for one user and without administrator rights.

mod replaced;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use rune_update::apply::{ApplyHostConfig, run_if_asked_with};
use rune_update::config::UpdaterConfig;
use rune_update::engine::UpdateEngine;
use rune_update::platform::Platform;
use rune_update::trust::TrustPolicy;
use rune_update::win_install::{ProductSpec, read_overlay_from_path};
use rune_update::windows::supervisor::SupervisorConfig;
use rune_update::windows::{WindowsOptions, WindowsPlatform};

use super::{ARTIFACT, CHANNEL, Errand, NAME, Release, SLUG, folder};
use replaced::ElectronInstall;

/// Longer than the app may take to close, which finishes sending first.
const TO_CLOSE: Duration = Duration::from_secs(60);
/// Windows may look through a new program before it lets it run. One that crashes is noticed at
/// once, whatever this is.
const TO_START: Duration = Duration::from_secs(120);

/// Marks a launch of the setup file by itself, in the words of Rune's installer.
const QUIET: &str = "--quiet";

pub(super) fn run_errand(release: Release) -> Option<Errand> {
    if let Some(errand) = set_up() {
        return Some(errand);
    }

    run_if_asked_with(
        ApplyHostConfig::new(|| None).with_windows(move || SupervisorConfig {
            product: Some(product(release)),
            exit_wait_ms: u32::try_from(TO_CLOSE.as_millis()).ok(),
            ready_timeout: Some(TO_START),
            ..SupervisorConfig::default()
        }),
    );

    None
}

/// Runs the setup file: a copy of the app that carries what it installs.
///
/// Rune installs what the file carries, in a second launch. This one comes first to understand the
/// Electron app's updater, which starts the file with other words, and to finish what only that app
/// left behind.
fn set_up() -> Option<Errand> {
    let file = std::env::current_exe().ok()?;
    let is_setup = matches!(read_overlay_from_path(&file), Ok(Some(_)));
    let words: Vec<_> = std::env::args_os().skip(1).collect();
    let says = |word: &str| words.iter().any(|said| said == word);

    if !is_setup || says(QUIET) {
        return None;
    }

    // Delete after 0.3.1: see the README. The Electron app starts this file in the folder that has to
    // be replaced, and Windows replaces no folder that a program was started in.
    _ = std::env::set_current_dir(std::env::temp_dir());

    let replaced = ElectronInstall::find();
    let mut install = Command::new(&file);
    install.arg(QUIET);

    if let Some(folder) = replaced.as_ref().and_then(ElectronInstall::folder) {
        install.arg("--root").arg(folder);
    }
    if !says("--updated") {
        install.arg("--desktop-shortcut");
    }
    // It installs an update as it quits, and then nobody asked for a window.
    if says("/S") && !says("--force-run") {
        install.arg("--no-launch");
    }

    if !install.status().is_ok_and(|ended| ended.success()) {
        return Some(Errand::NotInstalled);
    }
    if let Some(replaced) = replaced {
        replaced.forget();
    }

    Some(Errand::Done)
}

fn product(release: Release) -> ProductSpec {
    let mailbox = folder("APPDATA").map(|data| data.join(SLUG));

    ProductSpec::new(
        NAME,
        release.bundle_id,
        format!("{NAME}.exe"),
        release.version,
    )
    .with_app_artifact(SLUG, ARTIFACT)
    .with_channels(CHANNEL, CHANNEL)
    .with_protected_data_dirs(mailbox.into_iter().collect())
}

/// What Windows calls the part of the app that takes clicks on its notifications. The setup file
/// registers it.
pub fn toast_activator(release: Release) -> String {
    product(release).toast_activator()
}

/// The files are not signed: Windows cannot say who made them.
pub(super) fn trust() -> TrustPolicy {
    TrustPolicy::default()
}

pub(super) fn platform(
    app: &Path,
    _: UpdaterConfig,
    engine: Arc<UpdateEngine>,
    release: Release,
) -> Option<Arc<dyn Platform>> {
    let options = WindowsOptions {
        product: Some(product(release)),
        ..WindowsOptions::default()
    };
    let platform = WindowsPlatform::with_engine(app, engine, None, options)?;

    Some(platform)
}

pub(super) fn updates_folder(bundle_id: &str) -> Option<PathBuf> {
    Some(folder("LOCALAPPDATA")?.join(bundle_id).join("Updates"))
}
