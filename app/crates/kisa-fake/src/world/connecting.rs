//! The Add account window's sign-in. Any password is accepted and none is kept.

use kisa_contracts::{
    Account, AccountId, AccountProvider, DisplayName, Done, IndexStatus, MailServers,
    MicrosoftAccountSetup, PasswordAccountSetup, Reply, SetupTarget, SignInAgain, SignInMethod,
    UserError,
};
use kisa_shared::mail_servers::{
    MailPreset, is_microsoft_consumer_address, is_microsoft_mail_host, shown_provider,
};
use kisa_text::whitespace::trim;

use super::FakeWorld;

const CLOSED: &str = "Account setup is no longer open";
const INCOMING_UNREACHABLE: &str =
    "Could not reach the incoming mail server. Check its settings and your connection.";
const NOT_CONNECTED: &str = "This account is no longer connected.";

/// Names one opening of the setup window.
pub(crate) type SetupId = u64;

/// Names one sign-in, so that one that was stopped cannot finish later.
pub(crate) type SignInId = u64;

struct SignIn {
    done: Done<()>,
    id: SignInId,
    method: SignInMethod,
}

struct OpenSetup {
    id: SetupId,
    sign_in: Option<SignIn>,
    target: SetupTarget,
}

#[derive(Default)]
pub(crate) struct Connecting {
    is_microsoft_unavailable: bool,
    next: u64,
    open: Option<OpenSetup>,
}

/// Whom a sign-in is for, without the password.
pub(crate) struct AccountPlan {
    pub method: SignInMethod,
    pub email: String,
    pub name: Option<DisplayName>,
    pub servers: Option<MailServers>,
}

impl From<PasswordAccountSetup> for AccountPlan {
    /// The password is wiped here.
    fn from(setup: PasswordAccountSetup) -> Self {
        Self {
            email: setup.email,
            method: SignInMethod::Password,
            name: setup.name,
            servers: setup.servers,
        }
    }
}

impl From<MicrosoftAccountSetup> for AccountPlan {
    fn from(setup: MicrosoftAccountSetup) -> Self {
        Self {
            email: setup.email,
            method: SignInMethod::Microsoft,
            name: setup.name,
            servers: None,
        }
    }
}

pub(crate) enum Opened {
    /// The window that is open already serves the request.
    Focus(SetupId),
    Window(SetupId),
}

impl FakeWorld {
    pub fn set_microsoft_available(&mut self, available: bool) {
        self.connecting.is_microsoft_unavailable = !available;
    }

    /// Opens the window for a new account, or to sign a connected one in again.
    pub fn open_setup(&mut self, sign_in_again: Option<&AccountId>) -> Reply<Opened> {
        let sign_in_again = sign_in_again
            .map(|account_id| {
                self.account(account_id)
                    .map(|account| SignInAgain {
                        account_id: account_id.clone(),
                        method: if account.provider == AccountProvider::Outlook {
                            SignInMethod::Microsoft
                        } else {
                            SignInMethod::Password
                        },
                    })
                    .ok_or(NOT_CONNECTED)
            })
            .transpose()?;

        if let Some(open) = &self.connecting.open
            && (open.sign_in.is_some() || open.target.sign_in_again == sign_in_again)
        {
            return Ok(Opened::Focus(open.id));
        }

        let id = self.next_connecting_id();
        self.connecting.open = Some(OpenSetup {
            id,
            sign_in: None,
            target: SetupTarget {
                microsoft_available: !self.connecting.is_microsoft_unavailable,
                sign_in_again,
            },
        });

        Ok(Opened::Window(id))
    }

    fn next_connecting_id(&mut self) -> u64 {
        self.connecting.next += 1;
        self.connecting.next
    }

    fn setup(&mut self, id: SetupId) -> Option<&mut OpenSetup> {
        self.connecting.open.as_mut().filter(|open| open.id == id)
    }

    pub fn setup_target(&self, id: SetupId) -> Option<SetupTarget> {
        self.connecting
            .open
            .as_ref()
            .filter(|open| open.id == id)
            .map(|open| open.target.clone())
    }

    /// Registers a sign-in at once, so that cancelling or closing reaches it however long the
    /// call is held.
    pub fn start_sign_in(
        &mut self,
        id: SetupId,
        method: SignInMethod,
        done: Done<()>,
    ) -> Option<SignInId> {
        let sign_in = self.next_connecting_id();
        let refusal = match self.setup(id) {
            None => CLOSED,
            Some(open) if open.sign_in.is_some() => "Already signing in",
            Some(open) => match (&open.target.sign_in_again, method) {
                (Some(again), SignInMethod::Password)
                    if again.method == SignInMethod::Microsoft =>
                {
                    "This account signs in with Microsoft."
                }
                (Some(again), SignInMethod::Microsoft)
                    if again.method == SignInMethod::Password =>
                {
                    "This account signs in with a password."
                }
                _ => {
                    open.sign_in = Some(SignIn {
                        done,
                        id: sign_in,
                        method,
                    });
                    return Some(sign_in);
                }
            },
        };
        self.answer(done, Err(refusal.into()));

        None
    }

    /// Ends a sign-in that has not finished. Nothing is saved.
    fn stop_sign_in(&mut self, id: SetupId, message: &'static str) {
        if let Some(sign_in) = self.setup(id).and_then(|open| open.sign_in.take()) {
            self.answer(sign_in.done, Err(message.into()));
        }
    }

    /// Stops a sign-in that waits for the browser, and no other.
    pub fn cancel_microsoft_sign_in(&mut self, id: SetupId, message: &'static str) {
        let is_waiting = self
            .setup(id)
            .and_then(|open| open.sign_in.as_ref())
            .is_some_and(|sign_in| sign_in.method == SignInMethod::Microsoft);

        if is_waiting {
            self.stop_sign_in(id, message);
        }
    }

    pub fn close_setup(&mut self, id: SetupId) {
        self.stop_sign_in(id, "Account setup was closed");
        self.connecting.open.take_if(|open| open.id == id);
    }

    /// The servers answered. Does nothing for a sign-in that was stopped meanwhile.
    pub fn finish_sign_in(
        &mut self,
        id: SetupId,
        sign_in: SignInId,
        plan: Result<AccountPlan, &'static str>,
        failure: Option<UserError>,
    ) {
        let is_running = |open: &&mut OpenSetup| {
            open.sign_in
                .as_ref()
                .is_some_and(|running| running.id == sign_in)
        };
        let Some(open) = self.setup(id).filter(is_running) else {
            return;
        };
        let target = open.target.clone();
        let Some(SignIn { done, .. }) = open.sign_in.take() else {
            return;
        };
        let checked = plan
            .map_err(UserError::from)
            .and_then(|plan| self.plan_account(plan, target.sign_in_again.as_ref()));
        let unreachable = |account: &Account| match account.provider {
            AccountProvider::Gmail => "Could not reach Gmail. Check your connection and try again.",
            AccountProvider::Icloud => {
                "Could not reach iCloud Mail. Check your connection and try again."
            }
            AccountProvider::Imap => INCOMING_UNREACHABLE,
            AccountProvider::Outlook => {
                "Could not reach Microsoft. Check your connection and try again."
            }
        };
        let failure = failure.or_else(|| {
            let account = checked.as_ref().ok().filter(|_| self.is_offline)?;
            Some(unreachable(account).into())
        });
        let account = match (checked, failure) {
            (Err(error), _) | (Ok(_), Some(error)) => return self.answer(done, Err(error)),
            (Ok(account), None) => account,
        };

        if self.has_account(&account.account_id) {
            self.set_index_status(Some(&account.account_id), IndexStatus::Complete);
        } else {
            let progress = self.complete_progress(&account.account_id);
            self.accounts.push(account);
            self.set_progress(progress);
        }

        self.accounts_changed();
        self.connecting.open.take_if(|open| open.id == id);
        self.afterwards(Box::new(|shell| {
            if let Some(shell) = shell {
                shell.focus_main_window();
                shell.close_account_setup();
            }
            done(Ok(()));
        }));
    }

    fn plan_account(&self, plan: AccountPlan, again: Option<&SignInAgain>) -> Reply<Account> {
        let account_id =
            AccountId::new(plan.email.to_lowercase()).map_err(|_| "Could not save the account.")?;

        if let Some(again) = again {
            if again.account_id != account_id {
                return Err("This window signs in to another account.".into());
            }

            return self
                .account(&account_id)
                .cloned()
                .ok_or_else(|| NOT_CONNECTED.into());
        }

        let connected = self.account(&account_id);
        let provider = match plan.method {
            SignInMethod::Microsoft if self.connecting.is_microsoft_unavailable => {
                return Err("This build of Kisa can't sign in to Microsoft accounts.".into());
            }
            SignInMethod::Microsoft => AccountProvider::Outlook,
            SignInMethod::Password => password_provider(&plan)?,
        };

        // Microsoft's own page has proved who the user is, so signing in again that way is fine.
        match (connected, plan.method) {
            (None, _) => {}
            (Some(_), SignInMethod::Password) => {
                return Err("This account is already connected.".into());
            }
            (Some(account), SignInMethod::Microsoft)
                if account.provider != AccountProvider::Outlook =>
            {
                return Err("This address is already connected with a password.".into());
            }
            (Some(account), SignInMethod::Microsoft) => return Ok(account.clone()),
        }

        let name = plan.name.as_ref().map(|name| trim(name.as_str()));

        Ok(Account {
            account_id,
            display_name: name.filter(|name| !name.is_empty()).map(str::to_owned),
            provider,
        })
    }
}

/// Whose service the account is on, from its address or the servers typed for it.
fn password_provider(plan: &AccountPlan) -> Reply<AccountProvider> {
    const MICROSOFT: &str =
        "Outlook and Microsoft 365 accounts sign in with Microsoft, not a password.";

    if let Some(preset) = MailPreset::for_address(&plan.email) {
        return Ok(preset.provider());
    }

    match &plan.servers {
        None if is_microsoft_consumer_address(&plan.email) => Err(MICROSOFT.into()),
        None => Err("Enter the incoming and outgoing server settings.".into()),
        Some(servers) if is_microsoft_mail_host(&servers.imap.host) => Err(MICROSOFT.into()),
        Some(servers) => Ok(shown_provider(AccountProvider::Imap, &servers.imap.host)),
    }
}
