//! The fake itself: how to make one, and what a test can do to it.

use std::sync::Arc;
use std::time::Duration;

use kisa_contracts::{
    AccountId, AccountSetupService, AttachmentPreviewService, AttachmentRequest, AttentionReason,
    EpochMs, IndexProgress, IndexStatus, KisaEvent, Reply, ShellPort, StartupReply, UpdateStatus,
    UserError, WaitingChange, WindowId,
};

use crate::clock::{FakeClock, REFERENCE_NOW};
use crate::method::Method;
use crate::preview::FakePreview;
use crate::runtime::{Call, FakeExecutor, Immediate, Runtime};
use crate::scenario::Scenario;
use crate::setup::setup_service;
use crate::world::Opened;

/// How a fake is made. The default is what tests want: the reference captures' accounts and time,
/// every call answered at once, and no shell.
pub struct FakeOptions {
    pub scenario: Scenario,
    pub clock: FakeClock,
    pub executor: Arc<dyn FakeExecutor>,
    /// Shows windows and dialogs. Without one, opening a window succeeds and every dialog is
    /// cancelled.
    pub shell: Option<Arc<dyn ShellPort>>,
}

impl Default for FakeOptions {
    fn default() -> Self {
        Self {
            scenario: Scenario::Reference,
            clock: FakeClock::Fixed(REFERENCE_NOW),
            executor: Arc::new(Immediate),
            shell: None,
        }
    }
}

/// [`KisaService`](kisa_contracts::KisaService) over sample data in memory. Clones share one
/// world.
///
/// Beside the service's methods it has controls: hold, delay or fail any [`Method`], let time pass,
/// and put accounts in the states a screen has to show.
#[derive(Clone)]
pub struct FakeKisaService {
    pub(crate) runtime: Arc<Runtime>,
}

impl FakeKisaService {
    pub fn new(options: FakeOptions) -> Self {
        Self {
            runtime: Runtime::new(
                options.scenario.world(options.clock),
                options.executor,
                options.shell,
            ),
        }
    }

    /// A fake with the default options and this scenario.
    pub fn with(scenario: Scenario) -> Self {
        Self::new(FakeOptions {
            scenario,
            ..FakeOptions::default()
        })
    }

    // ------------------------------------------------------------ Calls

    /// Keeps calls to this method unanswered until [`release`](Self::release).
    pub fn hold(&self, method: Method) {
        self.runtime.hold(method);
    }

    /// Answers this method's held calls, in order, and holds it no more.
    pub fn release(&self, method: Method) {
        self.runtime.release(Some(method));
    }

    pub fn release_all(&self) {
        self.runtime.release(None);
    }

    /// Answers calls to this method only after some time.
    pub fn delay(&self, method: Method, delay: Duration) {
        self.runtime.delay(method, delay);
    }

    /// Fails the next call to this method; more of these fail the ones after it. A held send
    /// fails when its message leaves. Panics for a method that cannot fail.
    pub fn fail_next(&self, method: Method, error: impl Into<UserError>) {
        self.runtime.fail_next(method, error.into());
    }

    /// Fails every call to this method until [`restore`](Self::restore). Panics for a method that
    /// cannot fail.
    pub fn fail_until_restored(&self, method: Method, error: impl Into<UserError>) {
        self.runtime.fail_until_restored(method, error.into());
    }

    /// Ends every delay and lasting failure.
    pub fn restore(&self) {
        self.runtime.restore();
    }

    /// Every call so far, held ones included.
    pub fn calls(&self) -> Vec<Call> {
        self.runtime.calls()
    }

    pub fn clear_calls(&self) {
        self.runtime.clear_calls();
    }

    // ------------------------------------------------------------ Time and events

    pub fn now(&self) -> EpochMs {
        self.runtime.read(|world| world.now())
    }

    /// Lets time pass: held messages leave, scheduled ones come due, delayed calls are answered.
    pub fn advance(&self, by: Duration) {
        self.runtime.advance(by);
    }

    /// Sends an event as it is. The world does not change.
    pub fn emit(&self, event: KisaEvent) {
        self.runtime.change(|world| world.emit(event));
    }

    /// Makes a window known before its first request, so that it hears of draft changes.
    pub fn open_window(&self, window: WindowId) {
        self.runtime.change(|world| world.open_window(window));
    }

    // ------------------------------------------------------------ States

    /// Offline, whatever asks a server fails: changes, sending, attachments and sign-ins. Cached
    /// mail stays readable, and due mail waits. Accounts report that they cannot sync.
    pub fn set_offline(&self, offline: bool) {
        self.runtime.change(|world| {
            world.is_offline = offline;
            let status = if offline {
                IndexStatus::Failed
            } else {
                IndexStatus::Complete
            };
            world.set_index_status(None, status);
        });
    }

    /// Shows the account as one whose server refuses its sign-in, until it signs in again.
    pub fn refuse_sign_in(&self, account_id: &AccountId) {
        self.runtime
            .change(|world| world.set_index_status(Some(account_id), IndexStatus::Paused));
    }

    pub fn set_index_progress(&self, progress: IndexProgress) {
        self.runtime.change(|world| world.set_progress(progress));
    }

    pub fn set_waiting_changes(&self, account_id: AccountId, changes: Vec<WaitingChange>) {
        self.runtime
            .change(|world| world.set_waiting_changes(account_id, changes));
    }

    pub fn set_syncing(&self, accounts: Vec<AccountId>) {
        self.runtime.change(|world| world.set_syncing(accounts));
    }

    /// Delivers a new unread message to an account's inbox, in a conversation of its own.
    pub fn receive_mail(&self, account_id: &AccountId, from: &str, subject: &str, html: &str) {
        self.runtime
            .change(|world| world.receive_new(account_id, from, subject, html));
    }

    /// Makes the next scheduled message that comes due need the user's attention.
    pub fn fail_next_scheduled_delivery(&self, reason: AttentionReason) {
        self.runtime
            .change(|world| world.fail_next_delivery(reason));
    }

    pub fn set_update_status(&self, status: UpdateStatus) {
        self.runtime.change(|world| {
            world.set_update_status(status);
        });
    }

    /// Has starting the app end this way; `None` lets it start.
    pub fn set_startup_failure(&self, failure: Option<StartupReply>) {
        self.runtime
            .change(|world| world.app.startup_failure = failure);
    }

    /// Whether the sign-in screen says that an older database did not carry over.
    pub fn set_legacy_database_notice(&self, shown: bool) {
        self.runtime
            .change(|world| world.app.legacy_database_notice = shown);
    }

    /// Whether the Add account window offers Microsoft sign-in, from its next opening on.
    pub fn set_microsoft_available(&self, available: bool) {
        self.runtime
            .change(|world| world.set_microsoft_available(available));
    }

    // ------------------------------------------------------------ Window services

    /// The service of an Add account window, for a test that draws one without a shell. Opening
    /// one replaces another, unless it already serves this request.
    pub fn account_setup(
        &self,
        sign_in_again: Option<&AccountId>,
    ) -> Reply<Arc<dyn AccountSetupService>> {
        self.runtime.change(|world| {
            let id = match world.open_setup(sign_in_again)? {
                Opened::Focus(id) | Opened::Window(id) => id,
            };

            setup_service(world, Arc::clone(&self.runtime), id)
                .ok_or_else(|| kisa_contracts::fallback::OPEN_ACCOUNT_SETUP.into())
        })
    }

    /// The service of an attachment preview window.
    pub fn attachment_preview(
        &self,
        request: AttachmentRequest,
    ) -> Arc<dyn AttachmentPreviewService> {
        Arc::new(FakePreview::new(self.clone(), request))
    }
}
