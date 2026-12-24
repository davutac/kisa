//! One attachment preview window's service, and saving an attachment from either window.

use std::fs;
use std::path::PathBuf;

use kisa_contracts::{
    AttachmentPreview, AttachmentPreviewService, AttachmentRequest, Done, Reply, SaveFileDialog,
    SaveOutcome, WindowId, fallback,
};

use crate::FakeKisaService;
use crate::method::Method;
use crate::world::FakeWorld;

pub(crate) struct FakePreview {
    request: AttachmentRequest,
    service: FakeKisaService,
}

impl FakePreview {
    pub fn new(service: FakeKisaService, request: AttachmentRequest) -> Self {
        Self { request, service }
    }
}

impl AttachmentPreviewService for FakePreview {
    fn load(&self, done: Done<AttachmentPreview>) {
        let request = self.request.clone();
        self.service.ask(
            Method::AttachmentPreviewLoad,
            format!("{request:?}"),
            done,
            move |world| world.attachment_preview(&request),
        );
    }

    fn save(&self, owner: WindowId, done: Done<SaveOutcome>) {
        let request = self.request.clone();
        self.service.start(
            Method::AttachmentPreviewSave,
            format!("{owner:?} {request:?}"),
            done,
            move |world, done| save_attachment(world, owner, &request, done),
        );
    }
}

/// Asks where to save and writes the file there. Without a shell to ask, it is as if the user had
/// cancelled.
pub(crate) fn save_attachment(
    world: &mut FakeWorld,
    owner: WindowId,
    request: &AttachmentRequest,
    done: Done<SaveOutcome>,
) {
    if let Err(error) = world.enter(owner, fallback::SAVE_DIALOG_UNAVAILABLE) {
        return world.answer(done, Err(error));
    }

    let attachment = match world.received_attachment(request) {
        Ok(attachment) => attachment,
        Err(error) => return world.answer(done, Err(error)),
    };

    world.afterwards(Box::new(move |shell| {
        let Some(shell) = shell else {
            return done(Ok(SaveOutcome::Cancelled));
        };
        let dialog = SaveFileDialog {
            title: "Save attachment".into(),
            default_name: attachment.filename,
            filters: Vec::new(),
            parent: Some(owner),
        };
        let bytes = attachment.bytes;
        shell.choose_save_path(
            dialog,
            Box::new(move |chosen| done(write_to(chosen, &bytes))),
        );
    }));
}

fn write_to(chosen: Reply<Option<PathBuf>>, bytes: &[u8]) -> Reply<SaveOutcome> {
    match chosen? {
        None => Ok(SaveOutcome::Cancelled),
        Some(path) => fs::write(path, bytes)
            .map(|()| SaveOutcome::Saved)
            .map_err(|_| fallback::SAVE_ATTACHMENT.into()),
    }
}
