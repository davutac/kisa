//! This module's scenes; see `crate::scenes`.

use crate::nav::{self, Page};
use crate::scenes::Scene;
use crate::ui::Ui;
use crate::windows::MAIN;
use kisa_contracts::{
    AccountId, AttentionReason, DraftAttachment, DraftId, DraftInput, DraftKind, HtmlAndText,
    KisaService, ScheduleRequest, ScheduledKey, UserFile,
};
use kisa_fake::{FakeKisaService, Scenario};
use rune::Tx;
use std::time::Duration;

const HOUR: i64 = 60 * 60 * 1000;
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// The capture is `scheduled-list`. The others show one that waits for the user, and a list that
/// scrolls.
pub(crate) const SCENES: &[Scene] = &[
    Scene::new("scheduled-list", open).scenario(Scenario::Populated),
    Scene::new("scheduled-attention", open)
        .scenario(Scenario::Populated)
        .prepare(|fake| {
            fake.fail_next_scheduled_delivery(AttentionReason::OutcomeUnknown);
            fake.advance(DAY);
        }),
    Scene::new("scheduled-long", open)
        .scenario(Scenario::Populated)
        .prepare(fill),
];

fn open(ui: &mut Ui, tx: &mut Tx) {
    nav::toggle_page(ui, Page::Scheduled, tx);
}

/// More emails than fit, some with more attachments than a row shows.
fn fill(fake: &FakeKisaService) {
    let account_id = AccountId::new("maya@fernhill.example").expect("an address");
    for number in 1..=40 {
        let fake = fake.clone();
        let key = ScheduledKey {
            account_id: account_id.clone(),
            draft_id: DraftId::new(format!("long-{number}")).expect("an id"),
        };
        let names = ["Cargo.toml", "README.md", "src/lib.rs", "src/ui.rs"];
        let files = names.iter().take(number % 5).filter_map(|name| {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(name);
            UserFile::from_a_file_the_user_picked_dropped_or_pasted(path, "").ok()
        });
        fake.clone().authorize_outgoing_attachments(
            MAIN,
            files.collect(),
            Box::new(move |files| {
                let subject = format!("Number {number}");
                schedule(
                    &fake,
                    &key,
                    &subject,
                    number as i64,
                    files.unwrap_or_default(),
                );
            }),
        );
    }
}

pub(super) fn schedule(
    fake: &FakeKisaService,
    key: &ScheduledKey,
    subject: &str,
    hours: i64,
    attachments: Vec<DraftAttachment>,
) {
    let request = ScheduleRequest {
        key: key.clone(),
        draft: DraftInput {
            account_id: Some(key.account_id.clone()),
            attachments,
            bcc: Vec::new(),
            body: HtmlAndText {
                html: "<p>See you at noon.</p>".to_owned(),
                text: "See you at noon.".to_owned(),
            },
            cc: Vec::new(),
            id: key.draft_id.clone(),
            kind: DraftKind::New,
            message_id: None,
            signature: None,
            signature_removed: false,
            subject: subject.to_owned(),
            thread_id: None,
            to: vec!["someone@example.com".to_owned()],
        },
        scheduled_at: fake.now() + hours * HOUR,
    };
    fake.schedule_mail(
        MAIN,
        request,
        Box::new(|reply| assert_eq!(reply.err(), None)),
    );
}
