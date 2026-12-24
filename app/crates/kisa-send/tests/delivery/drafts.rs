use kisa_contracts::{DraftChange, DraftInput, KisaEvent};

use crate::support::{App, OTHER_WINDOW, WINDOW, draft, key};

#[tokio::test(start_paused = true)]
async fn each_window_gets_its_own_references_to_a_drafts_files() {
    let app = App::start().await;
    let (_, attachment) = app.attach("notes.txt", "text");
    let input = DraftInput {
        attachments: vec![attachment.clone()],
        ..draft(&key("draft"))
    };
    app.drafts.save(WINDOW, input).await.expect("it is saved");

    let events = app.events.lock().expect("no panic");
    let shown: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            KisaEvent::DraftChanged {
                to,
                change: DraftChange::Upsert(draft),
            } => Some((*to, draft.input.attachments[0].clone())),
            _ => None,
        })
        .collect();

    let [(first, own), (second, others)] = &shown[..] else {
        panic!("both windows are told");
    };
    assert_eq!((*first, *second), (WINDOW, OTHER_WINDOW));
    assert_eq!(*own, attachment);
    assert_ne!(others.reference_id, attachment.reference_id);
    for (window, attachment) in &shown {
        assert!(
            app.attachments
                .records(*window, std::slice::from_ref(attachment))
                .is_ok()
        );
    }
    assert!(
        app.attachments
            .records(OTHER_WINDOW, &[attachment])
            .is_err()
    );
}
