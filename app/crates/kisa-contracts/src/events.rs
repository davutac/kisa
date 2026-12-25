//! What the service tells the UI without being asked.

use crate::accounts::Account;
use crate::ai::{AiQuestionId, AiQuestionStep};
use crate::ids::{AccountId, WindowId};
use crate::mail::{
    BulkOperation, DraftChange, IndexProgress, ThreadListChange, TrustedImageSender, WaitingChange,
};
use crate::reply::Reply;
use crate::scheduled::{OutcomeIntent, OutcomeKind, ScheduledChangeKind, ScheduledKey};
use crate::settings::{AccountSettings, ImportProgress};
use crate::templates::TemplateChange;
use crate::updates::UpdateStatus;
use crate::writing_styles::WritingStyle;

/// Requests the engine makes of the desktop, such as opening a window, are not events: they go
/// through [`ShellPort`](crate::ShellPort), so a fake service cannot open windows.
#[derive(Clone, Debug, PartialEq)]
pub enum KisaEvent {
    /// Quitting has begun: show the closing overlay.
    AppClosing,
    AccountsChanged(Reply<Vec<Account>>),
    AccountSettingsChanged(Reply<Vec<AccountSettings>>),
    /// For a question that is over it means nothing.
    AiQuestionProgress {
        id: AiQuestionId,
        step: AiQuestionStep,
    },
    TemplateChanged(TemplateChange),
    DatabaseImportProgress(ImportProgress),
    /// Sent once per open window, because the attachment references inside are that window's.
    DraftChanged {
        to: WindowId,
        change: DraftChange,
    },
    /// Its own event, so progress does not reload lists.
    IndexProgressChanged(Vec<IndexProgress>),
    LabelCatalogChanged {
        account_id: AccountId,
    },
    /// The accounts syncing now.
    SyncStatusChanged {
        account_ids: Vec<AccountId>,
    },
    /// A change that nobody waited for could not be made, and never will be: the user made it before
    /// Kisa was last closed. The lists show again what the cache holds.
    MailChangeFailed {
        account_id: AccountId,
        operation: BulkOperation,
        threads: usize,
    },
    /// The changes of the account that its server does not have yet, in the order they were made: all
    /// but those a request still waits for, whose sender shows them itself.
    MailChangesWaiting {
        account_id: AccountId,
        changes: Vec<WaitingChange>,
    },
    /// The ordered changes of one completed operation.
    ThreadListUpdated {
        changes: Vec<ThreadListChange>,
    },
    ScheduledMailChanged {
        key: ScheduledKey,
        kind: ScheduledChangeKind,
    },
    /// For the main window only, and only while it has declared itself ready.
    ScheduledOutcome {
        key: ScheduledKey,
        intent: OutcomeIntent,
        kind: OutcomeKind,
    },
    TrustedImageSendersChanged(Reply<Vec<TrustedImageSender>>),
    UpdateStatus(UpdateStatus),
    /// All of them, in their order.
    WritingStylesChanged(Vec<WritingStyle>),
}

/// Receives events in the order the service sent them, on any thread. It must not block and must
/// not call back into the service from `send`.
pub trait EventSink: Send + Sync {
    fn send(&self, event: KisaEvent);
}

impl<F: Fn(KisaEvent) + Send + Sync> EventSink for F {
    fn send(&self, event: KisaEvent) {
        self(event);
    }
}

/// Keeps a subscription alive. Dropping it unsubscribes.
#[must_use = "dropping a subscription ends it"]
pub struct Subscription(Option<Box<dyn FnOnce() + Send>>);

impl Subscription {
    pub fn new(unsubscribe: impl FnOnce() + Send + 'static) -> Self {
        Self(Some(Box::new(unsubscribe)))
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        if let Some(unsubscribe) = self.0.take() {
            unsubscribe();
        }
    }
}
