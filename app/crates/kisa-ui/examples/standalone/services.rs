//! Services that answer from memory.

use kisa_contracts::{
    AccountSetupService, AttachmentPreview, AttachmentPreviewService, Done, MicrosoftAccountSetup,
    PasswordAccountSetup, SaveOutcome, SetupTarget, UserError, WindowId, fallback,
};
use std::sync::Mutex;

pub struct FakeSetup {
    target: SetupTarget,
    waiting: Mutex<Option<Done<()>>>,
}

impl FakeSetup {
    pub fn new(target: SetupTarget) -> Self {
        Self {
            target,
            waiting: Mutex::new(None),
        }
    }

    fn wait(&self, done: Option<Done<()>>) -> Option<Done<()>> {
        self.waiting
            .lock()
            .ok()
            .and_then(|mut waiting| std::mem::replace(&mut *waiting, done))
    }
}

impl AccountSetupService for FakeSetup {
    fn target(&self) -> SetupTarget {
        self.target.clone()
    }

    fn submit(&self, setup: PasswordAccountSetup, done: Done<()>) {
        if setup.password.expose() == "wrong" {
            done(Err(UserError::from(fallback::ACCOUNT_SETUP_SUBMIT)));
        } else {
            self.wait(Some(done));
        }
    }

    fn sign_in_with_microsoft(&self, _: MicrosoftAccountSetup, done: Done<()>) {
        self.wait(Some(done));
    }

    fn cancel_microsoft_sign_in(&self) {
        if let Some(done) = self.wait(None) {
            done(Err(UserError::from(
                fallback::ACCOUNT_SETUP_SIGN_IN_WITH_MICROSOFT,
            )));
        }
    }

    fn close(&self) {
        self.wait(None);
    }
}

#[derive(Clone, Copy)]
pub enum Answers {
    Never,
    Fails,
    Gives(fn() -> AttachmentPreview),
}

/// Saving always fails, which is the state worth looking at.
pub struct FakePreview(pub Answers);

impl AttachmentPreviewService for FakePreview {
    fn load(&self, done: Done<AttachmentPreview>) {
        match self.0 {
            Answers::Never => {}
            Answers::Fails => done(Err(UserError::from(fallback::ATTACHMENT_PREVIEW_LOAD))),
            Answers::Gives(file) => done(Ok(file())),
        }
    }

    fn save(&self, _: WindowId, done: Done<SaveOutcome>) {
        done(Err(UserError::from(fallback::ATTACHMENT_PREVIEW_SAVE)));
    }
}
