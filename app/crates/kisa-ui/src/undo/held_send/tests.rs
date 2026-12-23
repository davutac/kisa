use super::*;
use crate::scenes::started;
use crate::windows::MAIN;
use kisa_contracts::{AccountId, DraftKind, HtmlAndText};
use kisa_fake::{FakeKisaService, Method, Scenario};

const DELAY: Duration = Duration::from_secs(5);

fn send_one(ui: &mut Ui, tx: &mut Tx) -> DraftId {
    let account_id: AccountId = ui.data.accounts.ids().remove(0);
    let id = DraftId::new("draft-1").expect("an id");
    let body = HtmlAndText {
        html: "<p>See you at noon.</p>".to_owned(),
        text: "See you at noon.".to_owned(),
    };
    let to = vec!["Jonas <jonas@harborcoffee.example>".to_owned()];
    let draft = DraftInput {
        account_id: Some(account_id.clone()),
        attachments: Vec::new(),
        bcc: Vec::new(),
        body: body.clone(),
        cc: Vec::new(),
        id: id.clone(),
        kind: DraftKind::New,
        message_id: None,
        signature: None,
        signature_removed: false,
        subject: "Lunch".to_owned(),
        thread_id: None,
        to: to.clone(),
    };
    ui.ask(
        MAIN,
        {
            let draft = draft.clone();
            |service, done| service.save_draft(MAIN, draft, done)
        },
        |_, reply, _| assert!(reply.is_ok(), "the draft is saved"),
    );
    let message = NewMessage {
        account_id,
        attachments: Vec::new(),
        bcc: Vec::new(),
        body,
        cc: Vec::new(),
        draft_id: None,
        signature: None,
        subject: "Lunch".to_owned(),
        to,
    };
    let held = Held::New {
        message: Box::new(message),
        draft: Box::new(draft),
    };
    send(ui, MAIN, held, DELAY, tx);
    id
}

fn sends(fake: &FakeKisaService) -> usize {
    let calls = fake.calls();
    calls
        .iter()
        .filter(|call| call.method == Method::SendMessage)
        .count()
}

fn undo(ui: &mut Ui, tx: &mut Tx) {
    super::super::take(ui, MAIN, None, tx);
}

#[test]
fn undo_cancels_the_message_that_names_its_draft() {
    let (mut ui, fake) = started(Scenario::Reference);
    let tx = &mut Tx::default();
    let id = send_one(&mut ui, tx);
    ui.settle(tx);
    undo(&mut ui, tx);
    ui.settle(tx);

    let cancel = fake
        .calls()
        .into_iter()
        .find(|call| call.method == Method::CancelSend)
        .expect("the engine is asked to cancel");
    assert!(cancel.request.contains(id.as_str()));
    assert_eq!(sends(&fake), 1);
    assert_eq!(
        crate::nav::page(&ui),
        crate::nav::Page::Compose,
        "the draft was given back"
    );
}

#[test]
fn an_undo_that_comes_too_late_does_not_reopen_the_message() {
    let (mut ui, fake) = started(Scenario::Reference);
    let tx = &mut Tx::default();
    send_one(&mut ui, tx);
    ui.settle(tx);
    fake.hold(Method::CancelSend);
    undo(&mut ui, tx);
    // It leaves while the cancellation is on its way.
    fake.advance(Duration::from_mins(1));
    fake.release(Method::CancelSend);
    ui.settle(tx);

    assert!(ui.main().compose.reopened.is_none());
    assert_eq!(
        crate::nav::page(&ui),
        crate::nav::Page::Mailbox,
        "sending it again must not be invited"
    );
}

#[test]
fn a_reply_taken_back_is_expected_by_its_conversation_only_until_then() {
    let (mut ui, _fake) = started(Scenario::Reference);
    let tx = &mut Tx::default();
    let id = DraftId::new("reply-1").expect("an id");
    reply::expect_draft(&mut ui, id.clone());
    assert!(reply::is_draft_expected(&ui, &id));
    let undoing = Undoing {
        win: MAIN,
        offer: OfferId(1),
        restore: None,
    };
    canceled(&mut ui, &id, undoing, Ok(CancelOutcome::TooLate), tx);
    assert!(!reply::is_draft_expected(&ui, &id));
}
