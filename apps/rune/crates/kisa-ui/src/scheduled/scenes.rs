//! This module's scenes; see `crate::scenes`.

use crate::nav::{self, Page};
use crate::scenes::Scene;
use crate::ui::Ui;
use kisa_contracts::AttentionReason;
use kisa_fake::Scenario;
use rune::Tx;
use std::time::Duration;

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// The capture is `scheduled-list`. The other shows one that waits for the user.
pub(crate) const SCENES: &[Scene] = &[
    Scene::new("scheduled-list", open).scenario(Scenario::Populated),
    Scene::new("scheduled-attention", open)
        .scenario(Scenario::Populated)
        .prepare(|fake| {
            fake.fail_next_scheduled_delivery(AttentionReason::OutcomeUnknown);
            fake.advance(DAY);
        }),
];

fn open(ui: &mut Ui, tx: &mut Tx) {
    nav::toggle_page(ui, Page::Scheduled, tx);
}
