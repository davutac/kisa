//! Everything the fake knows, in plain vectors. One lock guards it all; see
//! [`runtime`](crate::runtime).
//!
//! A change records what it causes in the outbox: events, answers and timers. None of them runs
//! while the world is locked.

mod accounts;
mod actions;
mod ai;
mod attachments;
mod connecting;
mod demo;
mod drafts;
mod import;
mod labels;
mod mail;
mod progress;
mod reading;
mod sample;
mod scheduled;
mod search;
mod senders;
mod sending;
mod settings;
mod signature_images;
mod templates;
mod updates;
mod writing_styles;

use std::mem;
use std::time::Duration;

use kisa_contracts::{
    Account, AccountId, AiProviderStatus, AiSettings, AppInfo, AppSettings, AppTheme, Done,
    DoneBare, EpochMs, IndexProgress, KisaEvent, LoginItemSettings, Reply, ShellPort, StartupReply,
    TrustedImageSender, UserError, WindowId,
};

use crate::clock::{Clock, FakeClock, to_millis};
use crate::runtime::{Afterwards, Outbox, WorldTimer};

pub(crate) use connecting::{AccountPlan, Opened, SetupId};

/// What an unconnected account answers, as the engine does.
const NOT_CONNECTED: &str = "This account is not connected";

pub(crate) struct FakeWorld {
    pub clock: Clock,
    outbox: Outbox,
    windows: Windows,
    next_id: u64,

    /// Whether no server answers. Reading goes on, since it needs none.
    pub is_offline: bool,
    pub app: App,
    pub accounts: Vec<Account>,
    pub messages: Vec<mail::Message>,
    pub labels: Vec<labels::UserLabel>,
    pub syncing: Vec<AccountId>,
    pub progress: Vec<IndexProgress>,
    pub trusted: Vec<TrustedImageSender>,

    pub drafts: Vec<drafts::StoredDraft>,
    files: attachments::Files,
    held: Vec<sending::HeldSend>,
    scheduled: scheduled::Schedule,

    settings: Vec<kisa_contracts::AccountSettings>,
    signature_images: signature_images::SignatureImages,
    pub templates: Vec<kisa_contracts::Template>,
    pub writing_styles: Vec<kisa_contracts::WritingStyle>,
    pub ai_settings: AiSettings,
    pub ai_providers: Vec<AiProviderStatus>,
    pub updates: updates::Updates,
    import: import::Import,
    connecting: connecting::Connecting,
}

/// App-wide state that no other module changes.
pub(crate) struct App {
    pub info: AppInfo,
    pub settings: AppSettings,
    pub theme: AppTheme,
    pub login_item: LoginItemSettings,
    pub login_item_supported: bool,
    pub legacy_database_notice: bool,
    /// Set to have starting end this way instead.
    pub startup_failure: Option<StartupReply>,
}

/// Which windows are open. A window is known from its first request or from
/// [`open_window`](crate::FakeKisaService::open_window), and is never open again once it closed.
#[derive(Default)]
struct Windows {
    open: Vec<WindowId>,
    closed: Vec<WindowId>,
}

impl FakeWorld {
    pub fn empty(clock: FakeClock) -> Self {
        Self {
            clock: Clock::new(clock),
            outbox: Outbox::default(),
            windows: Windows::default(),
            next_id: 0,
            is_offline: false,
            app: App {
                info: AppInfo {
                    version: "0.2.4".into(),
                    rune_revision: "a29d16a1a9af".into(),
                },
                settings: AppSettings::default(),
                theme: AppTheme::System,
                login_item: LoginItemSettings::default(),
                login_item_supported: true,
                legacy_database_notice: false,
                startup_failure: None,
            },
            accounts: Vec::new(),
            messages: Vec::new(),
            labels: Vec::new(),
            syncing: Vec::new(),
            progress: Vec::new(),
            trusted: Vec::new(),
            drafts: Vec::new(),
            files: attachments::Files::default(),
            held: Vec::new(),
            scheduled: scheduled::Schedule::default(),
            settings: Vec::new(),
            signature_images: signature_images::SignatureImages::default(),
            templates: Vec::new(),
            writing_styles: writing_styles::first(),
            ai_settings: AiSettings::default(),
            ai_providers: ai::providers(),
            updates: updates::Updates::default(),
            import: import::Import::default(),
            connecting: connecting::Connecting::default(),
        }
    }

    pub fn now(&self) -> EpochMs {
        self.clock.now()
    }

    /// A name no other thing in this world has. Counted, not random, so runs repeat exactly.
    fn next_id(&mut self, kind: &str) -> String {
        self.next_id += 1;
        format!("{kind}-{}", self.next_id)
    }

    // ------------------------------------------------------------ Outbox

    pub fn take_outbox(&mut self) -> Outbox {
        mem::take(&mut self.outbox)
    }

    /// Drops what has happened so far, keeping the timers.
    pub fn forget_events(&mut self) {
        self.outbox.events.clear();
        self.outbox.after.clear();
    }

    pub fn emit(&mut self, event: KisaEvent) {
        self.outbox.events.push(event);
    }

    pub fn answer<T: Send + 'static>(&mut self, done: Done<T>, reply: Reply<T>) {
        self.afterwards(Box::new(move |_| done(reply)));
    }

    pub fn answer_bare<T: Send + 'static>(&mut self, done: DoneBare<T>, reply: T) {
        self.afterwards(Box::new(move |_| done(reply)));
    }

    pub fn afterwards(&mut self, step: Afterwards) {
        self.outbox.after.push(step);
    }

    /// Asks the shell to do something that answers for the caller. Without a shell it is as if it
    /// had succeeded, so that a test without windows still gets its answer.
    pub fn ask_shell(
        &mut self,
        done: Done<()>,
        ask: impl FnOnce(&dyn ShellPort, Done<()>) + Send + 'static,
    ) {
        self.afterwards(Box::new(move |shell| match shell {
            Some(shell) => ask(shell, done),
            None => done(Ok(())),
        }));
    }

    /// Tells the shell something that it does not answer.
    pub fn tell_shell(&mut self, tell: impl FnOnce(&dyn ShellPort) + Send + 'static) {
        self.afterwards(Box::new(|shell| {
            if let Some(shell) = shell {
                tell(shell);
            }
        }));
    }

    pub fn later(&mut self, after: Duration, job: impl FnOnce(&mut Self) + Send + 'static) {
        self.at(self.now().saturating_add(to_millis(after)), job);
    }

    fn at(&mut self, due: EpochMs, job: impl FnOnce(&mut Self) + Send + 'static) {
        let job: WorldTimer = Box::new(job);
        self.outbox.timers.push((due, job));
    }

    // ------------------------------------------------------------ Windows

    /// Notes that a window made a request, or refuses it with `closed` once the window has closed.
    pub fn enter(&mut self, window: WindowId, closed: &'static str) -> Reply<()> {
        if self.windows.closed.contains(&window) {
            return Err(closed.into());
        }

        self.open_window(window);
        Ok(())
    }

    pub fn open_window(&mut self, window: WindowId) {
        if !self.windows.open.contains(&window) && !self.windows.closed.contains(&window) {
            self.windows.open.push(window);
        }
    }

    /// Releases what the window owned. A message it sent still waits out its delay and leaves.
    pub fn close_window(&mut self, window: WindowId) {
        self.windows.open.retain(|open| *open != window);

        if !self.windows.closed.contains(&window) {
            self.windows.closed.push(window);
        }

        self.files.release(window);
        self.signature_images.release(window);
        self.release_outcomes(window);
    }

    // ------------------------------------------------------------ Accounts

    fn has_account(&self, account_id: &AccountId) -> bool {
        self.account(account_id).is_some()
    }

    fn account(&self, account_id: &AccountId) -> Option<&Account> {
        self.accounts
            .iter()
            .find(|account| account.account_id == *account_id)
    }

    fn require_account(&self, account_id: &AccountId) -> Reply<&Account> {
        self.account(account_id)
            .ok_or_else(|| UserError::from(NOT_CONNECTED))
    }

    /// An account whose mail server answers.
    fn require_server(&self, account_id: &AccountId) -> Reply<&Account> {
        let account = self.require_account(account_id)?;

        if self.is_offline {
            Err("The connection to the mail server failed".into())
        } else {
            Ok(account)
        }
    }
}
