//! Which files each window may attach. A window names them by references that mean nothing in
//! another window, and never sees their paths.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kisa_contracts::{
    DraftAttachment, ImageBytes, InvalidRequest, MAX_OUTGOING_ATTACHMENT_COUNT, ReferenceId,
    UserFile, WindowId, fallback,
};
use kisa_shared::attachment::{
    MAX_INLINE_IMAGE_BYTES, MAX_INLINE_MESSAGE_BYTES, is_outgoing_inline_image,
};
use kisa_store::drafts::StoredDraftAttachment;
use uuid::Uuid;

use super::AttachmentError;
use super::files::{OpenedAttachment, check_total, identify, total_size};
use super::inline_ids::recover_inline_content_ids;

#[derive(Default)]
pub struct OutgoingAttachments {
    windows: Mutex<HashMap<WindowId, Window>>,
}

#[derive(Default)]
struct Window {
    authorized: HashMap<ReferenceId, StoredDraftAttachment>,
    /// It closed while something it asked for was still under way.
    is_closed: bool,
    holds: usize,
}

/// Keeps what a window may attach while what it asked for is under way, also if it closes meanwhile.
pub struct Hold {
    attachments: Arc<OutgoingAttachments>,
    owner: WindowId,
}

impl Drop for Hold {
    fn drop(&mut self) {
        let mut windows = self.attachments.lock();

        if let Some(window) = windows.get_mut(&self.owner) {
            window.holds -= 1;

            if window.holds == 0 && window.is_closed {
                windows.remove(&self.owner);
            }
        }
    }
}

impl OutgoingAttachments {
    pub fn hold(self: &Arc<Self>, owner: WindowId) -> Hold {
        self.lock().entry(owner).or_default().holds += 1;

        Hold {
            attachments: Arc::clone(self),
            owner,
        }
    }

    /// Lets the window attach files the user chose in it.
    pub fn authorize(
        &self,
        owner: WindowId,
        files: &[UserFile],
    ) -> Result<Vec<DraftAttachment>, AttachmentError> {
        if files.len() > MAX_OUTGOING_ATTACHMENT_COUNT {
            return Err(AttachmentError::refused(
                "Too many attachments were selected",
            ));
        }

        let records = identify(files)?;
        let mut windows = self.lock();
        let window = windows.entry(owner).or_default();
        window.is_closed = false;

        records
            .into_iter()
            .map(|record| window.register(record))
            .collect()
    }

    /// Lets the window attach what a stored draft had attached. `entries` has `None` for one that
    /// cannot be read; the draft shows it as unavailable rather than losing it without a word.
    pub fn restore(
        &self,
        owner: WindowId,
        entries: Vec<Option<StoredDraftAttachment>>,
        body_html: &str,
    ) -> Vec<DraftAttachment> {
        if entries.len() > MAX_OUTGOING_ATTACHMENT_COUNT {
            return unavailable().into_iter().collect();
        }

        let entries = match entries.iter().cloned().collect::<Option<Vec<_>>>() {
            Some(records) => recover_inline_content_ids(body_html, records)
                .into_iter()
                .map(Some)
                .collect(),
            None => entries,
        };
        let mut windows = self.lock();
        let window = windows.entry(owner).or_default();
        window.is_closed = false;

        entries
            .into_iter()
            .filter_map(|entry| {
                entry
                    .and_then(|record| window.register(record).ok())
                    .or_else(unavailable)
            })
            .collect()
    }

    /// The files behind what a window wants to keep in a draft.
    pub fn records(
        &self,
        owner: WindowId,
        attachments: &[DraftAttachment],
    ) -> Result<Vec<StoredDraftAttachment>, AttachmentError> {
        let asked: Vec<_> = attachments
            .iter()
            .map(|attachment| (&attachment.reference_id, attachment.content_id.as_ref()))
            .collect();
        let (references, content_ids): (Vec<_>, Vec<_>) = asked.iter().copied().unzip();
        let content_ids: Vec<_> = content_ids.into_iter().flatten().collect();
        check_ids(&references)?;
        check_ids(&content_ids)?;

        let windows = self.lock();
        let authorized = windows.get(&owner).map(|window| &window.authorized);
        let records = asked
            .into_iter()
            .map(|(reference, content_id)| {
                let record = authorized
                    .and_then(|authorized| authorized.get(reference))
                    .ok_or_else(no_longer_authorized)?;

                if content_id.is_some() && !can_be_inline(record) {
                    return Err(AttachmentError::refused(
                        "Only JPEG, PNG, GIF, and WebP images up to 2 MB can be inserted inline",
                    ));
                }

                Ok(StoredDraftAttachment {
                    content_id: content_id.cloned(),
                    ..record.clone()
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        check_total(&records)?;

        if total_size(records.iter().filter(|record| record.content_id.is_some()))
            > MAX_INLINE_MESSAGE_BYTES
        {
            return Err(AttachmentError::refused(
                "Inline images can total up to 8 MB",
            ));
        }

        Ok(records)
    }

    /// The bytes of an image in the text, for the composer to draw.
    pub fn inline_image_preview(
        &self,
        owner: WindowId,
        reference: &ReferenceId,
    ) -> Result<ImageBytes, AttachmentError> {
        let record = self
            .lock()
            .get(&owner)
            .and_then(|window| window.authorized.get(reference))
            .cloned()
            .ok_or_else(no_longer_authorized)?;

        if record.content_id.is_none() || !can_be_inline(&record) {
            return Err(AttachmentError::refused(
                fallback::INLINE_IMAGE_PREVIEW_UNAVAILABLE,
            ));
        }

        let image = OpenedAttachment::open(record)?.read()?;

        Ok(ImageBytes {
            bytes: image.bytes,
            media_type: image.media_type,
        })
    }

    /// Takes back everything a window was allowed, once nothing [holds](Self::hold) it.
    pub fn window_closed(&self, owner: WindowId) {
        let mut windows = self.lock();

        match windows.get_mut(&owner) {
            Some(window) if window.holds > 0 => window.is_closed = true,
            _ => drop(windows.remove(&owner)),
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<WindowId, Window>> {
        self.windows.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Window {
    /// The same attachment keeps its reference, also once it is Kisa's copy rather than the user's
    /// file, so what the window holds stays good.
    fn register(
        &mut self,
        record: StoredDraftAttachment,
    ) -> Result<DraftAttachment, AttachmentError> {
        let known = self
            .authorized
            .iter()
            .find(|(_, known)| known.id == record.id)
            .map(|(reference, _)| reference.clone());
        let reference_id = match known {
            Some(reference) => reference,
            None => new_id(ReferenceId::new)?,
        };
        let attachment = DraftAttachment {
            content_id: record.content_id.clone(),
            filename: record.filename.clone(),
            id: record.id.clone(),
            media_type: record.media_type.clone(),
            reference_id: reference_id.clone(),
            size: record.size,
        };
        self.authorized.insert(reference_id, record);

        Ok(attachment)
    }
}

fn can_be_inline(record: &StoredDraftAttachment) -> bool {
    is_outgoing_inline_image(&record.media_type) && record.size <= MAX_INLINE_IMAGE_BYTES
}

fn check_ids<T: Eq + Hash>(ids: &[T]) -> Result<(), AttachmentError> {
    let are_distinct = ids.iter().collect::<HashSet<_>>().len() == ids.len();

    if ids.len() > MAX_OUTGOING_ATTACHMENT_COUNT || !are_distinct {
        return Err(AttachmentError::refused(
            "Attachment authorization is invalid",
        ));
    }

    Ok(())
}

fn no_longer_authorized() -> AttachmentError {
    AttachmentError::refused("An attachment is no longer authorized; attach it again")
}

/// Stands for something that was attached. No window holds its reference, so it cannot be sent.
fn unavailable() -> Option<DraftAttachment> {
    let id = format!("unavailable-{}", Uuid::new_v4());

    Some(DraftAttachment {
        content_id: None,
        filename: "Attachment unavailable — remove and reattach".to_owned(),
        media_type: "application/octet-stream".to_owned(),
        reference_id: ReferenceId::new(id.as_str()).ok()?,
        id,
        size: 0,
    })
}

fn new_id<T>(make: impl FnOnce(String) -> Result<T, InvalidRequest>) -> Result<T, AttachmentError> {
    make(Uuid::new_v4().to_string()).map_err(|_| AttachmentError::Unavailable)
}
