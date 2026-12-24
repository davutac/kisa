//! The state of the Add account surface and everything that changes it.
//!
//! It sends the sign-in to its service once per attempt and gets back only
//! success or a worded failure; the engine takes the surface down once the
//! account is saved. A Microsoft sign-in happens in the browser, so this only
//! starts it, waits, and can stop it.

use super::form::{Field, Form, Mode, Problem, problem_again, provider_again};
use kisa_contracts::{
    AccountProvider, AccountSetupService, AppPassword, Done, InvalidRequest, MicrosoftAccountSetup,
    PasswordAccountSetup, Reply, SetupTarget, SignInMethod, UserError, Zeroizing, fallback,
};
use kisa_kit::ui::scroll_area::ScrollBar;
use kisa_kit::ui::select::SelectState;
use rune::{SecretInput, Tx};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Runs a change to the setup surface on the UI thread, from any thread. The
/// host makes it from its `AppHandle`; it drops the change when the surface is
/// gone.
pub type Post = Arc<dyn Fn(Change) + Send + Sync>;
pub type Change = Box<dyn FnOnce(&mut AccountSetup, &mut Tx) + Send>;

/// A sign-in that waits for its answer.
pub(super) struct Attempt {
    pub method: SignInMethod,
    /// Tells its answer from the answers of attempts before it, also of another
    /// surface that this one replaced.
    number: u64,
    /// The user stopped it, so that its failure is no error to report.
    stopped: bool,
}

impl Attempt {
    fn new(method: SignInMethod) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self {
            method,
            number: NEXT.fetch_add(1, Ordering::Relaxed),
            stopped: false,
        }
    }
}

/// Add account, or Sign in again when the service says so. It has no `Debug`:
/// it holds the password while that is typed.
pub struct AccountSetup {
    service: Arc<dyn AccountSetupService>,
    post: Post,
    pub(super) target: SetupTarget,
    /// `None` until the user picks one, which the surface asks first.
    pub(super) provider: Option<AccountProvider>,
    /// The provider the user went back from, which the first step focuses, and
    /// which says that the step was reached by going back.
    pub(super) returned_from: Option<AccountProvider>,
    pub(super) form: Form,
    pub(super) password: SecretInput,
    /// Whether the form was sent once: only then does it say what is missing.
    pub(super) tried: bool,
    pub(super) pending: Option<Attempt>,
    pub(super) error: Option<UserError>,
    pub(super) imap_security: SelectState,
    pub(super) smtp_security: SelectState,
    pub(super) bar: ScrollBar,
}

impl AccountSetup {
    pub fn new(service: Arc<dyn AccountSetupService>, post: Post) -> Self {
        let target = service.target();
        let again = target.sign_in_again.as_ref();
        Self {
            provider: again.map(provider_again),
            form: again.map_or_else(Form::new, Form::sign_in_again),
            service,
            post,
            target,
            returned_from: None,
            password: SecretInput::empty(),
            tried: false,
            pending: None,
            error: None,
            imap_security: SelectState::default(),
            smtp_security: SelectState::default(),
            bar: ScrollBar::default(),
        }
    }

    /// Call it in the change that brings the surface up. The first control takes
    /// the focus, with its ring as on a page that has just loaded.
    pub fn opened(&self, tx: &mut Tx) {
        self.focus_step(true, tx);
    }

    pub(super) fn signing_in_again(&self) -> bool {
        self.target.sign_in_again.is_some()
    }

    fn first_control(&self) -> &'static str {
        match (&self.target.sign_in_again, self.provider) {
            (Some(account), _) => match account.method {
                SignInMethod::Password => Field::Password.key(),
                // Nothing is typed here: Return in the address starts the sign-in.
                SignInMethod::Microsoft => Field::Email.key(),
            },
            (None, Some(_)) => Field::Name.key(),
            (None, None) => {
                super::provider_step::key(self.returned_from.unwrap_or(AccountProvider::Gmail))
            }
        }
    }

    fn focus_step(&self, ring: bool, tx: &mut Tx) {
        tx.focus_when_shown(self.first_control(), ring);
    }

    pub(super) fn pick(&mut self, provider: AccountProvider, tx: &mut Tx) {
        self.change_provider(Some(provider), tx);
    }

    pub(super) fn go_back(&mut self, tx: &mut Tx) {
        if self.pending.is_none() && !self.signing_in_again() {
            self.returned_from = self.provider;
            self.change_provider(None, tx);
        }
    }

    /// A password belongs to the provider it was typed for, and so does every
    /// message about it.
    fn change_provider(&mut self, provider: Option<AccountProvider>, tx: &mut Tx) {
        self.error = None;
        self.tried = false;
        self.password.clear_and_hide();
        self.provider = provider;
        self.bar = ScrollBar::default();
        self.focus_step(tx.by_keys(), tx);
        // The step slides in, whatever caused the change.
        tx.animated();
    }

    /// Typing makes the last failure old.
    pub(super) fn edited(&mut self) {
        self.error = None;
    }

    pub(super) fn microsoft_unavailable(&self, mode: Mode) -> bool {
        mode.method() == SignInMethod::Microsoft && !self.target.microsoft_available
    }

    pub(super) fn problem(&self) -> Option<Problem> {
        let has_password = !self.password.is_empty();
        match (&self.target.sign_in_again, self.provider) {
            (Some(account), _) => problem_again(account, has_password),
            (None, Some(provider)) => self.form.problem(provider, has_password),
            (None, None) => None,
        }
    }

    pub(super) fn submit(&mut self, tx: &mut Tx) {
        let Some(provider) = self.provider.filter(|_| self.pending.is_none()) else {
            return;
        };
        let mode = Mode::of(provider, &self.form.email.text);
        if self.microsoft_unavailable(mode) {
            return;
        }
        self.tried = true;
        self.error = None;
        if let Some(problem) = self.problem() {
            tx.focus(problem.field.key(), true);
            return;
        }

        let started = match mode.method() {
            SignInMethod::Microsoft => self.start_microsoft(),
            SignInMethod::Password => self.start_password(provider),
        };
        if started.is_err() {
            self.failed(UserError::from(fallback::ACCOUNT_SETUP_SUBMIT), tx);
        }
    }

    fn start_microsoft(&mut self) -> Result<(), InvalidRequest> {
        let setup = match &self.target.sign_in_again {
            Some(account) => MicrosoftAccountSetup {
                email: account.account_id.as_str().to_owned(),
                name: None,
            },
            None => self.form.microsoft()?,
        };
        let done = self.wait(SignInMethod::Microsoft);
        self.service.sign_in_with_microsoft(setup, done);
        Ok(())
    }

    /// Signing in again it carries the account's address and the password only:
    /// the engine signs in with the servers it has.
    fn start_password(&mut self, provider: AccountProvider) -> Result<(), InvalidRequest> {
        let password = self.take_password()?;
        let setup = match &self.target.sign_in_again {
            Some(account) => PasswordAccountSetup {
                email: account.account_id.as_str().to_owned(),
                name: None,
                password,
                servers: None,
            },
            None => PasswordAccountSetup {
                email: self.form.address(),
                name: self.form.display_name()?,
                password,
                servers: self.form.servers(provider)?,
            },
        };
        let done = self.wait(SignInMethod::Password);
        self.service.submit(setup, done);
        Ok(())
    }

    /// The one place the password leaves its field. The field is wiped in the
    /// same step and keeps only as many dots as it showed, so that it does not
    /// look empty while the sign-in waits.
    fn take_password(&mut self) -> Result<AppPassword, InvalidRequest> {
        let typed = self
            .password
            .expose_secret(|password| Zeroizing::new(password.to_owned()));
        self.password.conceal();
        AppPassword::new(typed)
    }

    fn wait(&mut self, method: SignInMethod) -> Done<()> {
        let attempt = Attempt::new(method);
        let number = attempt.number;
        self.pending = Some(attempt);
        let post = self.post.clone();
        Box::new(move |reply| {
            post(Box::new(move |setup, tx| {
                setup.answered(number, reply, tx);
            }));
        })
    }

    fn answered(&mut self, number: u64, reply: Reply<()>, tx: &mut Tx) {
        let Some(attempt) = self.pending.take_if(|attempt| attempt.number == number) else {
            return;
        };
        match reply {
            Err(error) if !attempt.stopped => self.failed(error, tx),
            // On success the engine takes the surface down.
            _ => self.password.clear_and_hide(),
        }
    }

    /// The dots that stood for the password go too: it was sent and is gone, and
    /// has to be typed again.
    fn failed(&mut self, error: UserError, tx: &mut Tx) {
        self.pending = None;
        self.password.clear_and_hide();
        // An empty password field would otherwise say so beside the failure.
        self.tried = false;
        self.error = Some(error);
        tx.animated();
    }

    /// Cancel. While Microsoft waits on the browser it stops only the sign-in,
    /// whose answer comes back here. True when the surface should go.
    pub(super) fn cancel(&mut self) -> bool {
        if let Some(attempt) = &mut self.pending
            && attempt.method == SignInMethod::Microsoft
        {
            attempt.stopped = true;
            self.service.cancel_microsoft_sign_in();
            return false;
        }
        self.leave();
        true
    }

    /// Escape, or the surface closed some other way: gives up whatever runs.
    pub fn leave(&mut self) {
        self.password.clear_and_hide();
        self.service.close();
    }
}
