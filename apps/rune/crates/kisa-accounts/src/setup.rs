//! The Add account window: one is open at a time, with a target fixed when it opens.

use std::sync::{Arc, Mutex as StdMutex, MutexGuard, PoisonError};

use kisa_contracts::{
    AccountId, AccountProvider, AccountSetupService, DEMO_MODE_REFUSAL, Done,
    MicrosoftAccountSetup, PasswordAccountSetup, Reply, SetupTarget, ShellPort, SignInAgain,
    SignInMethod, fallback,
};
use kisa_mail::session::ImapConnector;
use kisa_mail::smtp::SmtpSignIn;
use tokio::runtime::Handle;
use tokio::sync::{Mutex, oneshot};
use tokio_util::sync::CancellationToken;

use crate::accounts::Accounts;
use crate::messages::{self, setup as text};
use crate::microsoft::account as microsoft;
use crate::password;
use crate::verify::MailServersCheck;

pub struct AccountSetupsParts {
    pub accounts: Arc<Accounts>,
    pub imap: Arc<dyn ImapConnector>,
    /// The window signs in to real servers, so demo mode never opens it.
    pub is_demo: bool,
    /// Where sign-ins run: the window's calls come from the UI thread.
    pub runtime: Handle,
    pub shell: Arc<dyn ShellPort>,
    pub smtp: Arc<dyn SmtpSignIn>,
}

/// Opens the Add account window, for a new account or to sign in to a connected one again.
#[derive(Clone)]
pub struct AccountSetups(Arc<Inner>);

struct Inner {
    accounts: Arc<Accounts>,
    servers: MailServersCheck,
    is_demo: bool,
    runtime: Handle,
    shell: Arc<dyn ShellPort>,
    /// The session of the open window. Never locked while the shell is called, which may call
    /// `close` back at once.
    current: StdMutex<Option<Arc<Session>>>,
    /// Held while a window is opened, brought forward or taken down, so that a sign-in that ends
    /// cannot take down a window that has just replaced its own.
    window: Mutex<()>,
}

impl AccountSetups {
    pub fn new(parts: AccountSetupsParts) -> Self {
        Self(Arc::new(Inner {
            accounts: parts.accounts,
            servers: MailServersCheck {
                imap: parts.imap,
                smtp: parts.smtp,
            },
            is_demo: parts.is_demo,
            runtime: parts.runtime,
            shell: parts.shell,
            current: StdMutex::default(),
            window: Mutex::default(),
        }))
    }

    /// Opens the window to add an account, or brings it forward when it is open.
    pub async fn open(&self) -> Reply<()> {
        self.open_for(None).await
    }

    /// Opens the window to sign in to a connected account again. How that account signs in is
    /// read here, so the window can choose neither another account nor another way.
    pub async fn open_sign_in(&self, account_id: AccountId) -> Reply<()> {
        let account = self
            .0
            .accounts
            .find(&account_id)
            .await?
            .ok_or(messages::NOT_CONNECTED)?;
        let method = if account.provider == AccountProvider::Outlook {
            SignInMethod::Microsoft
        } else {
            SignInMethod::Password
        };

        self.open_for(Some(SignInAgain { account_id, method }))
            .await
    }

    async fn open_for(&self, again: Option<SignInAgain>) -> Reply<()> {
        let setups = &self.0;
        if setups.is_demo {
            return Err(DEMO_MODE_REFUSAL.into());
        }

        let _window = setups.window.lock().await;
        let open = setups.current().clone();

        if let Some(open) = open {
            // It serves this request, or is busy signing in. Otherwise it was opened for
            // something else, and gives way.
            if open.is_running() || open.account_id() == again.as_ref().map(|it| &it.account_id) {
                setups.shell.focus_account_setup();
                return Ok(());
            }
            open.close();
        }

        let session = Arc::new(Session {
            setups: Arc::clone(setups),
            target: SetupTarget {
                microsoft_available: setups.accounts.sign_ins().microsoft().is_some(),
                sign_in_again: again,
            },
            closed: CancellationToken::new(),
            running: StdMutex::default(),
        });
        *setups.current() = Some(Arc::clone(&session));

        let (opened, is_open) = oneshot::channel();
        setups.shell.open_account_setup(
            Arc::new(SetupWindow(Arc::clone(&session))),
            Box::new(move |reply| drop(opened.send(reply))),
        );
        let reply = is_open
            .await
            .unwrap_or_else(|_| Err(fallback::OPEN_ACCOUNT_SETUP.into()));

        if reply.is_err() {
            session.close();
        }

        reply
    }
}

impl Inner {
    fn current(&self) -> MutexGuard<'_, Option<Arc<Session>>> {
        self.current.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What one window is for, and the sign-in it runs.
struct Session {
    setups: Arc<Inner>,
    target: SetupTarget,
    closed: CancellationToken,
    running: StdMutex<Option<Running>>,
}

/// One sign-in at a time, whichever way it is.
struct Running {
    method: SignInMethod,
    cancel: CancellationToken,
}

/// The app password is wrapped in the first, and goes no further than the sealed sign-in.
enum Request {
    Password(PasswordAccountSetup),
    Microsoft(MicrosoftAccountSetup),
}

impl Request {
    fn method(&self) -> SignInMethod {
        match self {
            Self::Password(_) => SignInMethod::Password,
            Self::Microsoft(_) => SignInMethod::Microsoft,
        }
    }
}

impl Session {
    fn account_id(&self) -> Option<&AccountId> {
        self.target
            .sign_in_again
            .as_ref()
            .map(|again| &again.account_id)
    }

    fn running(&self) -> MutexGuard<'_, Option<Running>> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn is_running(&self) -> bool {
        self.running().is_some()
    }

    fn close(&self) {
        self.closed.cancel();

        let mut current = self.setups.current();
        if current
            .as_deref()
            .is_some_and(|open| std::ptr::eq(open, self))
        {
            *current = None;
        }
    }

    fn start(self: &Arc<Self>, request: Request, done: Done<()>) {
        let method = request.method();
        let cancel = match self.begin(method) {
            Ok(cancel) => cancel,
            Err(refusal) => return done(Err(refusal.into())),
        };

        let runtime = &self.setups.runtime;
        let session = Arc::clone(self);
        // A task of its own, so that the window is answered even if it panics.
        let signing_in = runtime.spawn(async move { session.sign_in(request, &cancel).await });

        let session = Arc::clone(self);
        runtime.spawn(async move {
            let reply = signing_in
                .await
                .unwrap_or_else(|_| Err(fallback::ACCOUNT_SETUP_SUBMIT.into()));
            session.finish(method, &reply).await;
            done(reply);
        });
    }

    fn begin(&self, method: SignInMethod) -> Result<CancellationToken, &'static str> {
        let mut running = self.running();

        if self.closed.is_cancelled() {
            return Err(text::NOT_OPEN);
        }
        if running.is_some() {
            return Err(text::ALREADY_SIGNING_IN);
        }
        match (&self.target.sign_in_again, method) {
            (Some(again), SignInMethod::Password) if again.method != method => {
                return Err(messages::password::USES_MICROSOFT);
            }
            (Some(again), SignInMethod::Microsoft) if again.method != method => {
                return Err(messages::microsoft::USES_PASSWORD);
            }
            _ => {}
        }

        let cancel = CancellationToken::new();
        *running = Some(Running {
            method,
            cancel: cancel.clone(),
        });

        Ok(cancel)
    }

    /// Closing the window or cancelling stops the check, which drops its connections and closes
    /// the browser sign-in's listener. Once the servers have accepted the sign-in, saving it runs
    /// to the end.
    async fn sign_in(&self, request: Request, cancel: &CancellationToken) -> Reply<()> {
        let verified = tokio::select! {
            biased;
            () = self.closed.cancelled() => Err(text::CLOSED.into()),
            () = cancel.cancelled() => Err(messages::microsoft::CANCELLED.into()),
            verified = self.verify(request) => verified,
        }?;

        self.setups.accounts.save(verified).await
    }

    async fn verify(&self, request: Request) -> Reply<crate::verify::VerifiedSignIn> {
        let accounts = &self.setups.accounts;
        let servers = &self.setups.servers;

        match (request, self.account_id()) {
            (Request::Password(setup), None) => {
                password::verify_new(accounts, servers, setup).await
            }
            (Request::Password(setup), Some(account_id)) => {
                password::verify_again(accounts, servers, account_id, setup).await
            }
            (Request::Microsoft(setup), again) => {
                microsoft::verify(accounts, servers, &*self.setups.shell, again, setup).await
            }
        }
    }

    /// Takes the window down after a success, and lets it try again after a failure.
    async fn finish(&self, method: SignInMethod, reply: &Reply<()>) {
        let shell = &self.setups.shell;
        let _window = self.setups.window.lock().await;
        let is_open = !self.closed.is_cancelled();

        if reply.is_ok() {
            // Closed to begin with, so that nothing is submitted while it goes.
            self.close();
            shell.focus_main_window();
            if is_open {
                shell.close_account_setup();
            }
        } else if is_open && method == SignInMethod::Microsoft {
            // The user was last in the browser: Kisa comes forward to show what became of it.
            shell.focus_account_setup();
        }

        *self.running() = None;
    }
}

/// The window's only capability.
struct SetupWindow(Arc<Session>);

impl AccountSetupService for SetupWindow {
    fn target(&self) -> SetupTarget {
        self.0.target.clone()
    }

    fn submit(&self, setup: PasswordAccountSetup, done: Done<()>) {
        self.0.start(Request::Password(setup), done);
    }

    fn sign_in_with_microsoft(&self, setup: MicrosoftAccountSetup, done: Done<()>) {
        self.0.start(Request::Microsoft(setup), done);
    }

    fn cancel_microsoft_sign_in(&self) {
        if let Some(running) = &*self.0.running()
            && running.method == SignInMethod::Microsoft
        {
            running.cancel.cancel();
        }
    }

    fn close(&self) {
        self.0.close();
    }
}
