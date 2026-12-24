//! One Add account window's service.

use std::sync::Arc;

use kisa_contracts::{
    AccountId, AccountSetupService, Done, MicrosoftAccountSetup, PasswordAccountSetup, SetupTarget,
    SignInMethod,
};

use crate::method::Method;
use crate::runtime::Runtime;
use crate::world::{AccountPlan, FakeWorld, Opened, SetupId};

const CANCELLED: &str = "Microsoft sign-in was cancelled.";

pub(crate) struct FakeSetup {
    id: SetupId,
    runtime: Arc<Runtime>,
    /// Kept so that the window can read it after closing.
    target: SetupTarget,
}

/// Opens the window, or brings forward the one that already serves the request.
pub(crate) fn open_setup(
    world: &mut FakeWorld,
    runtime: Arc<Runtime>,
    sign_in_again: Option<&AccountId>,
    done: Done<()>,
) {
    let id = match world.open_setup(sign_in_again) {
        Err(error) => return world.answer(done, Err(error)),
        Ok(Opened::Focus(_)) => {
            return world.ask_shell(done, |shell, done| {
                shell.focus_account_setup();
                done(Ok(()));
            });
        }
        Ok(Opened::Window(id)) => id,
    };

    if let Some(service) = setup_service(world, runtime, id) {
        world.ask_shell(done, move |shell, done| {
            shell.open_account_setup(service, done);
        });
    }
}

pub(crate) fn setup_service(
    world: &FakeWorld,
    runtime: Arc<Runtime>,
    id: SetupId,
) -> Option<Arc<dyn AccountSetupService>> {
    let target = world.setup_target(id)?;

    Some(Arc::new(FakeSetup {
        id,
        runtime,
        target,
    }))
}

impl FakeSetup {
    fn sign_in(
        &self,
        method: Method,
        with: SignInMethod,
        plan: Result<AccountPlan, &'static str>,
        done: Done<()>,
    ) {
        let id = self.id;
        let Some(sign_in) = self
            .runtime
            .change(|world| world.start_sign_in(id, with, done))
        else {
            return;
        };
        self.runtime.call(
            method,
            String::new(),
            Box::new(move |world, failure| world.finish_sign_in(id, sign_in, plan, failure)),
        );
    }
}

impl AccountSetupService for FakeSetup {
    fn target(&self) -> SetupTarget {
        self.target.clone()
    }

    fn submit(&self, setup: PasswordAccountSetup, done: Done<()>) {
        let plan = match setup.validate() {
            Ok(()) => Ok(AccountPlan::from(setup)),
            Err(_) => Err("Check the email address, password and server settings."),
        };
        self.sign_in(
            Method::AccountSetupSubmit,
            SignInMethod::Password,
            plan,
            done,
        );
    }

    fn sign_in_with_microsoft(&self, setup: MicrosoftAccountSetup, done: Done<()>) {
        let plan = match setup.validate() {
            Ok(()) => Ok(AccountPlan::from(setup)),
            Err(_) => Err("Check the email address."),
        };
        self.sign_in(
            Method::AccountSetupSignInWithMicrosoft,
            SignInMethod::Microsoft,
            plan,
            done,
        );
    }

    fn cancel_microsoft_sign_in(&self) {
        self.runtime
            .change(|world| world.cancel_microsoft_sign_in(self.id, CANCELLED));
    }

    fn close(&self) {
        self.runtime.change(|world| world.close_setup(self.id));
    }
}
