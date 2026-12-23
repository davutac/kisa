//! What the test files share. Each uses its own part.
#![allow(dead_code)]

use std::sync::{Arc, Mutex, PoisonError};

use kisa_contracts::{
    AccountId, AttachmentCapability, BulkOperation, BulkRequest, Done, DraftId, DraftInput,
    DraftKind, HtmlAndText, KisaEvent, KisaService, Mailbox, MailboxPlace, NewMessage, Reply,
    SearchRequest, SendResult, Subscription, ThreadId, ThreadKey, ThreadPageRequest, ThreadSummary,
    WindowId,
};
use kisa_fake::FakeKisaService;

pub const WINDOW: WindowId = WindowId(1);
pub const BODY: &str = "The body of a secret plan";

/// Where a completion puts its reply. It fails the test when it is called twice.
pub struct Answer<T>(Arc<Mutex<Option<Reply<T>>>>);

impl<T: Send + 'static> Answer<T> {
    pub fn of(ask: impl FnOnce(Done<T>)) -> Self {
        let slot = Arc::new(Mutex::new(None));
        let answered = Arc::clone(&slot);
        ask(Box::new(move |reply| {
            let mut slot = answered.lock().unwrap_or_else(PoisonError::into_inner);
            assert!(slot.is_none(), "answered twice");
            *slot = Some(reply);
        }));
        Self(slot)
    }

    pub fn is_waiting(&self) -> bool {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_none()
    }

    pub fn reply(self) -> Reply<T> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .expect("no answer yet")
    }
}

pub fn ask<T: Send + 'static>(ask: impl FnOnce(Done<T>)) -> Reply<T> {
    Answer::of(ask).reply()
}

pub fn get<T: Send + 'static>(request: impl FnOnce(Done<T>)) -> T {
    ask(request).expect("an answer without an error")
}

/// The events since it was made.
pub struct Events {
    seen: Arc<Mutex<Vec<KisaEvent>>>,
    _subscription: Subscription,
}

impl Events {
    pub fn of(service: &FakeKisaService) -> Self {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        let subscription = service.subscribe(Arc::new(move |event| {
            sink.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(event);
        }));

        Self {
            seen,
            _subscription: subscription,
        }
    }

    pub fn take(&self) -> Vec<KisaEvent> {
        std::mem::take(&mut *self.seen.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

pub fn account(address: &str) -> AccountId {
    AccountId::new(address).expect("an address")
}

pub fn key(address: &str, thread: &str) -> ThreadKey {
    ThreadKey {
        account_id: account(address),
        thread_id: ThreadId::new(thread).expect("a thread id"),
    }
}

/// The conversations one account shows in a place.
pub fn listed(service: &FakeKisaService, address: &str, place: Mailbox) -> Vec<ThreadSummary> {
    get(|done| {
        service.list_cached_thread_page(
            ThreadPageRequest {
                account_ids: vec![account(address)],
                mailbox: Some(MailboxPlace::System(place)),
                ..ThreadPageRequest::default()
            },
            done,
        );
    })
    .threads
}

pub fn is_in(service: &FakeKisaService, key: &ThreadKey, place: Mailbox) -> bool {
    listed(service, key.account_id.as_str(), place)
        .iter()
        .any(|thread| thread.thread_id == key.thread_id)
}

/// How many messages in Sent have this subject.
pub fn sent_with(service: &FakeKisaService, address: &str, subject: &str) -> usize {
    listed(service, address, Mailbox::Sent)
        .iter()
        .filter(|thread| thread.subject == subject)
        .count()
}

pub fn act(service: &FakeKisaService, key: &ThreadKey, operation: BulkOperation) {
    let result = get(|done| {
        service.bulk_mutate_threads(
            BulkRequest {
                operation,
                threads: vec![key.clone()],
            },
            done,
        );
    });
    assert_eq!(result.succeeded, std::slice::from_ref(key));
}

pub fn draft(address: &str, id: &str, subject: &str) -> DraftInput {
    DraftInput {
        account_id: Some(account(address)),
        attachments: Vec::new(),
        bcc: Vec::new(),
        body: HtmlAndText {
            html: format!("<p>{BODY}</p>"),
            text: BODY.into(),
        },
        cc: Vec::new(),
        id: DraftId::new(id).expect("a draft id"),
        kind: DraftKind::New,
        message_id: None,
        signature: None,
        signature_removed: false,
        subject: subject.into(),
        thread_id: None,
        to: vec!["someone@else.example".into()],
    }
}

/// Sends a saved draft, as the composer does.
pub fn send(service: &FakeKisaService, draft: &DraftInput) -> Answer<SendResult> {
    get(|done| service.save_draft(WINDOW, draft.clone(), done));
    submit(service, draft, Vec::new())
}

pub fn submit(
    service: &FakeKisaService,
    draft: &DraftInput,
    attachments: Vec<AttachmentCapability>,
) -> Answer<SendResult> {
    let message = NewMessage {
        account_id: draft.account_id.clone().expect("an account"),
        attachments,
        bcc: Vec::new(),
        body: draft.body.clone(),
        cc: Vec::new(),
        draft_id: Some(draft.id.clone()),
        signature: None,
        subject: draft.subject.clone(),
        to: draft.to.clone(),
    };

    Answer::of(|done| service.send_message(WINDOW, message, done))
}

pub fn stash(service: &FakeKisaService, address: &str) -> Vec<DraftId> {
    get(|done| service.list_stashed_drafts(WINDOW, vec![account(address)], done))
        .into_iter()
        .map(|draft| draft.input.id)
        .collect()
}

pub fn search(service: &FakeKisaService, accounts: &[&str], text: &str) -> Vec<ThreadKey> {
    get(|done| {
        service.search_mail(
            SearchRequest {
                account_ids: accounts.iter().map(|address| account(address)).collect(),
                text: Some(text.into()),
                ..SearchRequest::default()
            },
            done,
        );
    })
    .threads
    .iter()
    .map(ThreadSummary::key)
    .collect()
}
