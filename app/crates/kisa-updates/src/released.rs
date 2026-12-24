//! Updates from Kisa's published releases, through Rune's updater.
//!
//! Rune finds, fetches and verifies the new app beside the running one. To install it, the new app
//! waits for this one to close, takes its place in one step and starts. If it does not get as far as
//! showing a window, this one is put back and opened again.

#[cfg(target_os = "linux")]
#[path = "released/linux.rs"]
mod system;
#[cfg(target_os = "macos")]
#[path = "released/macos.rs"]
mod system;
#[cfg(windows)]
#[path = "released/windows.rs"]
mod system;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use futures::FutureExt;
use futures::channel::oneshot;
use futures::future::BoxFuture;
use rune_update::config::UpdaterConfig;
use rune_update::engine::UpdateEngine;
use rune_update::feed::StaticJsonFeed;
use rune_update::machine::Target;
use rune_update::platform::{LastApplyFailure, Platform};
use rune_update::store::{ApplyFailureKind, FileUpdateStore};
use rune_update::transport::UreqTransport;
use rune_update::trust::{SignatureMode, TrustPolicy};
use tokio::task::spawn_blocking;

use crate::{Fetched, UpdateBackend, UpdateFailed};

#[cfg(windows)]
pub use system::toast_activator;

const NAME: &str = "Kisa";
/// What a release's `latest.json` says it is for: see `scripts/release-feed.ts`.
const SLUG: &str = "kisa";
const ARTIFACT: &str = "desktop";
const CHANNEL: &str = "stable";

/// Closes the app the way quitting does, once the user has nothing left to save. Then, and only if
/// it may close, it runs what it is given, and stays open after all when that says `false`.
pub type Leave = Arc<dyn Fn(Box<dyn FnOnce() -> bool + Send>) + Send + Sync>;

pub struct ReleasedUpdater {
    platform: Arc<dyn Platform>,
    leave: Leave,
    /// The installer of the version on offer, when the app cannot replace itself where it is: on a
    /// disk image, say.
    installer: Mutex<Option<String>>,
}

#[derive(Clone, Copy)]
pub struct Release {
    pub bundle_id: &'static str,
    pub version: &'static str,
    /// Apple has notarized every release. Builds that try the updater out are only signed. Nothing
    /// is notarized on other systems.
    pub is_notarized: bool,
}

/// What a launch was for, other than using the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Errand {
    Done,
    /// The setup file could not install the app, which the user has to be told.
    NotInstalled,
}

/// Installs or removes the app, or says which version this is, if the launch is for that. `None`
/// means that the user opened the app. Call it before anything else in `main`: the app being
/// replaced may still have the mailbox open.
pub fn run_errand(release: Release) -> Option<Errand> {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--version")
    {
        // How the updater makes sure that it fetched what the release says.
        println!("{SLUG} {} ({CHANNEL})", release.version);

        return Some(Errand::Done);
    }

    system::run_errand(release)
}

fn config(release: Release) -> Option<UpdaterConfig> {
    let mut config = UpdaterConfig::new(NAME, release.version).with_trust(TrustPolicy {
        // What a file must be is in `latest.json`, which comes over HTTPS from where the releases
        // are published. macOS also checks who signed the app.
        signature_mode: SignatureMode::Disabled,
        ..system::trust()
    });
    SLUG.clone_into(&mut config.app_slug);
    release.bundle_id.clone_into(&mut config.bundle_id);
    CHANNEL.clone_into(&mut config.feed_channel);
    config.updates_dir = Some(system::updates_folder(release.bundle_id)?);

    Some(config)
}

impl ReleasedUpdater {
    /// `feed` is where the newest release is described. `None` when this copy of the app was not
    /// installed in a way that lets it be replaced.
    pub fn new(feed: &str, release: Release, leave: Leave) -> Option<Self> {
        let config = config(release)?;
        let store = config.updates_dir.as_ref()?.join("updater-store.json");
        let feed = StaticJsonFeed::new(feed).with_expected_identity(SLUG, ARTIFACT, CHANNEL);
        let engine = UpdateEngine::new(
            config.clone(),
            Arc::new(feed),
            Arc::new(UreqTransport::new()),
            Arc::new(FileUpdateStore::new(store)),
        );
        let platform = system::platform(
            &std::env::current_exe().ok()?,
            config,
            Arc::new(engine),
            release,
        )?;

        Some(Self {
            platform,
            leave,
            installer: Mutex::new(None),
        })
    }

    fn installer(&self) -> MutexGuard<'_, Option<String>> {
        self.installer
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Rune's updater blocks, for as long as a download takes.
    async fn off_thread<T: Send + 'static>(
        &self,
        work: impl FnOnce(&dyn Platform) -> Result<T, String> + Send + 'static,
    ) -> Result<T, UpdateFailed> {
        let platform = Arc::clone(&self.platform);

        match spawn_blocking(move || work(&*platform)).await {
            Ok(Ok(done)) => Ok(done),
            Ok(Err(error)) => Err(failed(&error)),
            Err(error) => Err(failed(&error)),
        }
    }
}

impl UpdateBackend for ReleasedUpdater {
    fn check(&self) -> BoxFuture<'_, Result<Option<String>, UpdateFailed>> {
        async move {
            let found = self
                .off_thread(|platform| {
                    let found = platform.check()?;
                    let is_bad =
                        matches!(found, Some(Target::Restart(_))) && did_not_start(platform);

                    Ok(found.filter(|_| !is_bad))
                })
                .await?;
            let (version, installer) = match found {
                Some(Target::Restart(version)) => (Some(version), None),
                Some(Target::External { version, url }) => (Some(version), Some(url)),
                // Another copy of the app has already put it in place.
                Some(Target::Installed(_)) | None => (None, None),
            };
            *self.installer() = installer;

            Ok(version)
        }
        .boxed()
    }

    fn download<'a>(
        &'a self,
        progress: &'a (dyn Fn(f64) + Send + Sync),
    ) -> BoxFuture<'a, Result<Fetched, UpdateFailed>> {
        async move {
            let installer = self.installer().clone();
            if let Some(url) = installer {
                // The browser fetches it, and the update stays on offer.
                self.off_thread(move |platform| platform.external_install(&url))
                    .await?;

                return Ok(Fetched::InBrowser);
            }

            let (tell, mut told) = tokio::sync::watch::channel(0.0);
            let given_up = GiveUp(&*self.platform);
            let mut work = self
                .off_thread(move |platform| {
                    platform.stage(&|step, done, total| {
                        if step.downloads() && total > 0 {
                            tell.send_replace(percent(done, total));
                        }
                    })
                })
                .boxed();

            let done = loop {
                tokio::select! {
                    done = &mut work => break done,
                    Ok(()) = told.changed() => progress(*told.borrow_and_update()),
                }
            };
            std::mem::forget(given_up);

            done.map(|()| Fetched::Ready)
        }
        .boxed()
    }

    fn install(&self) -> BoxFuture<'_, Result<(), UpdateFailed>> {
        async move {
            let platform = Arc::clone(&self.platform);
            let (tell, told) = oneshot::channel();
            (self.leave)(Box::new(move || {
                let began = platform.install().map_err(|error| failed(&error));
                let is_leaving = began.is_ok();
                let _ = tell.send(began);

                is_leaving
            }));

            // The user may rather stay, and then nobody answers.
            told.await.unwrap_or(Ok(()))
        }
        .boxed()
    }
}

/// Stops a download that nobody waits for any more.
struct GiveUp<'a>(&'a dyn Platform);

impl Drop for GiveUp<'_> {
    fn drop(&mut self) {
        self.0.cancel_in_flight();
    }
}

/// The version on offer was installed before, did not start and was taken back. A release that is
/// built again, even under the same number, is another one.
fn did_not_start(platform: &dyn Platform) -> bool {
    let Some(LastApplyFailure {
        version,
        digest,
        kind: ApplyFailureKind::ReplacementCrashed,
        ..
    }) = platform.peek_last_apply_failure()
    else {
        return false;
    };

    platform
        .pending_version_digest()
        .is_some_and(|offered| offered == (version, digest))
}

#[expect(clippy::cast_precision_loss, reason = "a percentage needs no more")]
fn percent(done: u64, total: u64) -> f64 {
    done as f64 / total as f64 * 100.0
}

/// The folder a variable names, if it is one that can be used from anywhere.
#[cfg(not(target_os = "macos"))]
fn folder(variable: &str) -> Option<std::path::PathBuf> {
    std::env::var_os(variable)
        .map(std::path::PathBuf::from)
        .filter(|path| path.is_absolute())
}

fn failed(error: &dyn std::fmt::Display) -> UpdateFailed {
    tracing::warn!(%error, "an update failed");

    UpdateFailed
}
