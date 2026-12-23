//! Plays an update in development, so that its interface can be seen outside a release.

use std::time::Duration;

use futures::FutureExt;
use futures::future::BoxFuture;
use tokio::time::sleep;

use crate::{Fetched, UpdateBackend, UpdateFailed};

const VERSION: &str = "99.0.0";

/// Asks no server for anything. Installing fails, which returns to the start, so Check for updates in
/// Settings plays it again. `KISA_SIMULATE_UPDATE=1` turns it on in development builds.
pub struct SimulatedUpdater;

impl UpdateBackend for SimulatedUpdater {
    fn check(&self) -> BoxFuture<'_, Result<Option<String>, UpdateFailed>> {
        async { Ok(Some(VERSION.to_owned())) }.boxed()
    }

    fn download<'a>(
        &'a self,
        progress: &'a (dyn Fn(f64) + Send + Sync),
    ) -> BoxFuture<'a, Result<Fetched, UpdateFailed>> {
        async move {
            for tenth in 1..=10 {
                sleep(Duration::from_millis(300)).await;
                progress(f64::from(tenth * 10));
            }

            Ok(Fetched::Ready)
        }
        .boxed()
    }

    fn install(&self) -> BoxFuture<'_, Result<(), UpdateFailed>> {
        async { Err(UpdateFailed) }.boxed()
    }
}
