//! Files on their way out, and attachments of received mail.
//!
//! A window holds references to the files it attached, and turns them into capabilities that send
//! each file once. Neither works in another window, as in the real service.

use std::collections::HashSet;
use std::fs;
use std::sync::Arc;

use kisa_contracts::{
    AttachmentCapability, AttachmentPreview, AttachmentRequest, ContentId, DraftAttachment,
    EpochMs, ImageBytes, MAX_OUTGOING_ATTACHMENT_BYTES, MAX_OUTGOING_ATTACHMENT_COUNT,
    PrepareAttachment, ReferenceId, Reply, UserFile, WindowId, fallback,
};
use kisa_shared::attachment::{
    MAX_INLINE_IMAGE_BYTES, MAX_INLINE_MESSAGE_BYTES, attachment_preview_kind,
    is_outgoing_inline_image,
};
use kisa_text::filename::sanitize_attachment_filename;

use super::FakeWorld;
use super::mail::Attachment;

const CAPABILITY_LIFETIME_MS: EpochMs = 60_000;
const INVALID: &str = "Attachment authorization is invalid";
const NOT_AUTHORIZED: &str = "An attachment is no longer authorized; attach it again";
const TOO_LARGE: &str = "Attachments can total up to 25 MB";

/// A file the user attached. It is read at once, so the fake does not follow later changes to it.
#[derive(Clone)]
pub(crate) struct OutgoingFile {
    pub bytes: Arc<[u8]>,
    pub content_id: Option<ContentId>,
    pub filename: String,
    pub id: String,
    pub media_type: String,
}

impl OutgoingFile {
    fn size(&self) -> u64 {
        self.bytes.len() as u64
    }

    fn with_content_id(&self, content_id: Option<&ContentId>) -> Reply<Self> {
        if content_id.is_some()
            && (!is_outgoing_inline_image(&self.media_type) || self.size() > MAX_INLINE_IMAGE_BYTES)
        {
            return Err(
                "Only JPEG, PNG, GIF, and WebP images up to 2 MB can be inserted inline".into(),
            );
        }

        Ok(Self {
            content_id: content_id.cloned(),
            ..self.clone()
        })
    }

    pub fn into_attachment(self, section: String) -> Attachment {
        Attachment {
            bytes: self.bytes,
            content_id: self.content_id,
            filename: self.filename,
            media_type: self.media_type,
            section,
        }
    }
}

struct Reference {
    file: OutgoingFile,
    id: ReferenceId,
    owner: WindowId,
}

struct Prepared {
    capability: AttachmentCapability,
    expires_at: EpochMs,
    file: OutgoingFile,
    owner: WindowId,
}

#[derive(Default)]
pub(crate) struct Files {
    prepared: Vec<Prepared>,
    references: Vec<Reference>,
}

impl Files {
    pub fn release(&mut self, window: WindowId) {
        self.references
            .retain(|reference| reference.owner != window);
        self.prepared.retain(|prepared| prepared.owner != window);
    }

    fn find(&self, owner: WindowId, id: &ReferenceId) -> Reply<&OutgoingFile> {
        self.references
            .iter()
            .find(|reference| reference.owner == owner && reference.id == *id)
            .map(|reference| &reference.file)
            .ok_or_else(|| NOT_AUTHORIZED.into())
    }
}

fn has_duplicates<'a>(content_ids: impl Iterator<Item = &'a ContentId>) -> bool {
    let mut seen = HashSet::new();
    let mut content_ids = content_ids;
    content_ids.any(|id| !seen.insert(id))
}

fn require_distinct<'a>(ids: impl ExactSizeIterator<Item = &'a ReferenceId>) -> Reply<()> {
    let count = ids.len();
    let distinct: HashSet<_> = ids.collect();

    if count > MAX_OUTGOING_ATTACHMENT_COUNT || distinct.len() != count {
        return Err(INVALID.into());
    }

    Ok(())
}

fn require_sizes(files: &[OutgoingFile]) -> Reply<()> {
    let total: u64 = files.iter().map(OutgoingFile::size).sum();
    let inline: u64 = files
        .iter()
        .filter(|file| file.content_id.is_some())
        .map(OutgoingFile::size)
        .sum();

    if total > MAX_OUTGOING_ATTACHMENT_BYTES {
        Err(TOO_LARGE.into())
    } else if inline > MAX_INLINE_MESSAGE_BYTES {
        Err("Inline images can total up to 8 MB".into())
    } else {
        Ok(())
    }
}

impl FakeWorld {
    pub fn authorize_attachments(
        &mut self,
        owner: WindowId,
        files: &[UserFile],
    ) -> Reply<Vec<DraftAttachment>> {
        self.enter(owner, fallback::ATTACHMENT_SELECTION_UNAVAILABLE)?;

        if files.len() > MAX_OUTGOING_ATTACHMENT_COUNT {
            return Err("Too many attachments were selected".into());
        }

        let mut read = Vec::with_capacity(files.len());

        for file in files {
            read.push(self.read_file(file)?);
        }

        if read.iter().map(OutgoingFile::size).sum::<u64>() > MAX_OUTGOING_ATTACHMENT_BYTES {
            return Err(TOO_LARGE.into());
        }

        Ok(self.refer_to(owner, &read))
    }

    fn read_file(&mut self, file: &UserFile) -> Reply<OutgoingFile> {
        const UNREADABLE: &str = "Could not authorize the selected attachment";
        let details = fs::metadata(file.path()).map_err(|_| UNREADABLE)?;

        if !details.is_file() {
            return Err("Only regular files can be attached".into());
        }

        // Before reading, so that a huge file is not taken into memory only to be refused.
        if details.len() > MAX_OUTGOING_ATTACHMENT_BYTES {
            return Err(TOO_LARGE.into());
        }

        let bytes = fs::read(file.path()).map_err(|_| UNREADABLE)?;
        let name = file.path().file_name().unwrap_or_default();

        Ok(OutgoingFile {
            bytes: bytes.into(),
            content_id: None,
            filename: name.to_string_lossy().into_owned(),
            id: self.next_id("file"),
            media_type: if file.media_type().is_empty() {
                "application/octet-stream".to_owned()
            } else {
                file.media_type().to_owned()
            },
        })
    }

    /// The files as one window may use them. A file keeps its reference within a window.
    pub(super) fn refer_to(
        &mut self,
        owner: WindowId,
        files: &[OutgoingFile],
    ) -> Vec<DraftAttachment> {
        files
            .iter()
            .map(|file| {
                let known = self
                    .files
                    .references
                    .iter()
                    .position(|known| known.owner == owner && known.file.id == file.id);
                let id = match known {
                    Some(index) => self.files.references.remove(index).id,
                    None => ReferenceId::new(self.next_id("reference")).expect("a counted id"),
                };
                self.files.references.push(Reference {
                    file: file.clone(),
                    id: id.clone(),
                    owner,
                });

                DraftAttachment {
                    content_id: file.content_id.clone(),
                    filename: file.filename.clone(),
                    id: file.id.clone(),
                    media_type: file.media_type.clone(),
                    reference_id: id,
                    size: file.size(),
                }
            })
            .collect()
    }

    /// The files behind a draft's attachments, to store with it.
    pub(super) fn files_of_draft(
        &self,
        owner: WindowId,
        attachments: &[DraftAttachment],
    ) -> Reply<Vec<OutgoingFile>> {
        require_distinct(
            attachments
                .iter()
                .map(|attachment| &attachment.reference_id),
        )?;

        if has_duplicates(attachments.iter().filter_map(|it| it.content_id.as_ref())) {
            return Err("Inline image authorization is invalid".into());
        }

        let files = attachments
            .iter()
            .map(|attachment| {
                self.files
                    .find(owner, &attachment.reference_id)?
                    .with_content_id(attachment.content_id.as_ref())
            })
            .collect::<Reply<Vec<_>>>()?;
        require_sizes(&files)?;

        Ok(files)
    }

    pub fn prepare_attachments(
        &mut self,
        owner: WindowId,
        attachments: &[PrepareAttachment],
    ) -> Reply<Vec<AttachmentCapability>> {
        self.enter(owner, fallback::ATTACHMENT_PREPARATION_UNAVAILABLE)?;
        require_distinct(
            attachments
                .iter()
                .map(|attachment| &attachment.reference_id),
        )?;

        if has_duplicates(attachments.iter().filter_map(|it| it.content_id.as_ref())) {
            return Err(INVALID.into());
        }

        let files = attachments
            .iter()
            .map(|attachment| {
                self.files
                    .find(owner, &attachment.reference_id)?
                    .with_content_id(attachment.content_id.as_ref())
            })
            .collect::<Reply<Vec<_>>>()?;
        require_sizes(&files)?;
        let expires_at = self.now().saturating_add(CAPABILITY_LIFETIME_MS);

        Ok(files
            .into_iter()
            .map(|file| {
                let capability =
                    AttachmentCapability::new(self.next_id("capability")).expect("a counted id");
                self.files.prepared.push(Prepared {
                    capability: capability.clone(),
                    expires_at,
                    file,
                    owner,
                });
                capability
            })
            .collect())
    }

    /// The files to send. All of the capabilities must hold, and each works once.
    pub(super) fn consume_attachments(
        &mut self,
        owner: WindowId,
        capabilities: &[AttachmentCapability],
    ) -> Reply<Vec<OutgoingFile>> {
        let distinct: HashSet<_> = capabilities.iter().collect();

        if distinct.len() != capabilities.len() {
            return Err(INVALID.into());
        }

        let now = self.now();
        let files = capabilities
            .iter()
            .map(|capability| {
                self.files
                    .prepared
                    .iter()
                    .find(|prepared| {
                        prepared.capability == *capability
                            && prepared.owner == owner
                            && prepared.expires_at > now
                    })
                    .map(|prepared| prepared.file.clone())
                    .ok_or_else(|| "Attachment authorization expired; attach the file again".into())
            })
            .collect::<Reply<Vec<_>>>()?;
        self.files
            .prepared
            .retain(|prepared| !distinct.contains(&prepared.capability));

        Ok(files)
    }

    pub fn inline_image(&mut self, owner: WindowId, id: &ReferenceId) -> Reply<ImageBytes> {
        self.enter(owner, fallback::INLINE_IMAGE_PREVIEW_UNAVAILABLE)?;
        let file = self.files.find(owner, id)?;

        if file.content_id.is_none()
            || !is_outgoing_inline_image(&file.media_type)
            || file.size() > MAX_INLINE_IMAGE_BYTES
        {
            return Err(fallback::INLINE_IMAGE_PREVIEW_UNAVAILABLE.into());
        }

        Ok(ImageBytes {
            bytes: Arc::clone(&file.bytes),
            media_type: file.media_type.clone(),
        })
    }

    // ------------------------------------------------------------ Received attachments

    /// A received attachment, under a file name that is safe to show and save.
    pub fn received_attachment(&self, request: &AttachmentRequest) -> Reply<Attachment> {
        if self.is_offline {
            return Err(fallback::ATTACHMENT_PREVIEW_LOAD.into());
        }

        let section = request
            .part_id
            .as_deref()
            .unwrap_or(request.attachment_id.as_str());

        self.messages
            .iter()
            .filter(|message| {
                message.account_id == request.account_id && message.id == request.message_id
            })
            .flat_map(|message| &message.attachments)
            .find(|attachment| attachment.section == section)
            .map(|attachment| Attachment {
                filename: sanitize_attachment_filename(&attachment.filename),
                ..attachment.clone()
            })
            .ok_or_else(|| "This attachment is not available yet".into())
    }

    pub fn attachment_preview(&self, request: &AttachmentRequest) -> Reply<AttachmentPreview> {
        let attachment = self.received_attachment(request)?;
        let kind = attachment_preview_kind(&attachment.filename, &attachment.media_type)
            .ok_or("This attachment cannot be previewed")?;

        Ok(AttachmentPreview {
            bytes: attachment.bytes,
            filename: attachment.filename,
            kind,
            media_type: attachment.media_type,
        })
    }
}
