//! App updates. Nothing is downloaded or installed; the states follow the real updater's.

use std::time::Duration;

use kisa_contracts::{Done, KisaEvent, UpdateStatus};

use super::FakeWorld;

/// As the TypeScript app's development simulation: a tenth every 300 ms.
const STEP_PERCENT: u8 = 10;
const STEP: Duration = Duration::from_millis(300);

pub(crate) struct Updates {
    /// The version the next check finds.
    pub offer: Option<String>,
    pub status: UpdateStatus,
}

impl Default for Updates {
    fn default() -> Self {
        Self {
            offer: None,
            status: UpdateStatus::Idle,
        }
    }
}

impl FakeWorld {
    pub fn set_update_status(&mut self, status: UpdateStatus) -> UpdateStatus {
        self.updates.status.clone_from(&status);
        self.emit(KisaEvent::UpdateStatus(status.clone()));
        status
    }

    pub fn check_for_updates(&mut self) -> UpdateStatus {
        match self.updates.status {
            UpdateStatus::Unsupported => self.set_update_status(UpdateStatus::Unsupported),
            UpdateStatus::Idle => {
                self.set_update_status(UpdateStatus::Checking);
                let found = match self.updates.offer.clone() {
                    Some(version) => UpdateStatus::Available { version },
                    None => UpdateStatus::Idle,
                };
                self.set_update_status(found)
            }
            _ => self.updates.status.clone(),
        }
    }

    /// Answers when the download is done.
    pub fn download_update(&mut self, done: Done<UpdateStatus>) {
        if let UpdateStatus::Available { version } = self.updates.status.clone() {
            self.set_update_status(UpdateStatus::Downloading {
                percent: 0,
                version: version.clone(),
            });
            self.download_step(0, version, done);
        } else {
            self.answer(done, Ok(self.updates.status.clone()));
        }
    }

    fn download_step(&mut self, percent: u8, version: String, done: Done<UpdateStatus>) {
        self.later(STEP, move |world| {
            let percent = percent + STEP_PERCENT;

            if percent >= 100 {
                let ready = world.set_update_status(UpdateStatus::Ready { version });
                world.answer(done, Ok(ready));
            } else {
                world.set_update_status(UpdateStatus::Downloading {
                    percent,
                    version: version.clone(),
                });
                world.download_step(percent, version, done);
            }
        });
    }
}
