//! Which files each window may attach. A window names them by references that mean nothing in
//! another window, and never sees their paths.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use kisa_contracts::{
    AttachmentCapability, ContentId, DraftAttachment, ImageBytes, InvalidRequest,
    MAX_OUTGOING_ATTACHMENT_COUNT, PrepareAttachment, ReferenceId, UserFile, WindowId, fallback,
};
use kisa_shared::attachment::{
    MAX_INLINE_IMAGE_BYTES, MAX_INLINE_MESSAGE_BYTES, is_outgoing_inline_image,
};
use kisa_store::drafts::StoredDraftAttachment;
use tokio::time::Instant;
use uuid::Uuid;

use super::AttachmentError;
use super::files::{OpenedAttachment, check_total, identify, total_size};
use super::inline_ids::recover_inline_content_ids;
use crate::outgoing_message::OutgoingAttachment;

/// How long a file prepared for sending stays open for it.
const PREPARED_FOR: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct OutgoingAttachments {
    windows: Mutex<HashMap<WindowId, Window>>,
}

#[derive(Default)]
struct Window {
    authorized: HashMap<ReferenceId, StoredDraftAttachment>,
    prepared: HashMap<AttachmentCapability, Prepared>,
}

struct Prepared {
    file: OpenedAttachment,
    expires_at: Instant,
}

impl OutgoingAttachments {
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
        self.resolve(
            owner,
            attachments
                .iter()
                .map(|attachment| (&attachment.reference_id, attachment.content_id.as_ref()))
                .collect(),
        )
    }

    /// Opens files to send, so that nothing put in their place afterwards can be sent instead.
    /// What this answers is good for one send, from this window, for a minute.
    pub fn prepare(
        &self,
        owner: WindowId,
        attachments: &[PrepareAttachment],
    ) -> Result<Vec<AttachmentCapability>, AttachmentError> {
        let records = self.resolve(
            owner,
            attachments
                .iter()
                .map(|attachment| (&attachment.reference_id, attachment.content_id.as_ref()))
                .collect(),
        )?;
        let opened: Vec<_> = records
            .into_iter()
            .map(OpenedAttachment::open)
            .collect::<Result<_, _>>()?;
        let expires_at = Instant::now() + PREPARED_FOR;
        let mut windows = self.lock();
        close_expired(&mut windows);
        let window = windows.entry(owner).or_default();

        opened
            .into_iter()
            .map(|file| {
                let capability = new_id(AttachmentCapability::new)?;
                let prepared = Prepared { file, expires_at };
                window.prepared.insert(capability.clone(), prepared);

                Ok(capability)
            })
            .collect()
    }

    /// Reads prepared files to send them.
    pub fn consume(
        &self,
        owner: WindowId,
        capabilities: &[AttachmentCapability],
    ) -> Result<Vec<OutgoingAttachment>, AttachmentError> {
        check_ids(capabilities)?;

        let prepared: Vec<_> = {
            let mut windows = self.lock();
            close_expired(&mut windows);
            let window = windows.get_mut(&owner).filter(|window| {
                capabilities
                    .iter()
                    .all(|capability| window.prepared.contains_key(capability))
            });

            match window {
                Some(window) => capabilities
                    .iter()
                    .filter_map(|capability| window.prepared.remove(capability))
                    .collect(),
                None if capabilities.is_empty() => Vec::new(),
                None => {
                    return Err(AttachmentError::refused(
                        "Attachment authorization expired; attach the file again",
                    ));
                }
            }
        };

        prepared
            .into_iter()
            .map(|prepared| prepared.file.read())
            .collect()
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

    /// Takes back everything a window was allowed.
    pub fn window_closed(&self, owner: WindowId) {
        self.lock().remove(&owner);
    }

    fn resolve(
        &self,
        owner: WindowId,
        asked: Vec<(&ReferenceId, Option<&ContentId>)>,
    ) -> Result<Vec<StoredDraftAttachment>, AttachmentError> {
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

fn close_expired(windows: &mut HashMap<WindowId, Window>) {
    let now = Instant::now();

    for window in windows.values_mut() {
        window
            .prepared
            .retain(|_, prepared| prepared.expires_at > now);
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
