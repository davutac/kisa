//! Recognizing the file the user chose, and reading it.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use kisa_contracts::{MAX_OUTGOING_ATTACHMENT_BYTES, UserFile};
use kisa_files::{FileId, canonicalize, open_in_place};
use kisa_store::drafts::StoredDraftAttachment;
use uuid::Uuid;

use super::AttachmentError;
use crate::outgoing_message::{OutgoingAttachment, is_media_type};

/// An open file that was, when opened, the one described.
pub(super) struct OpenedAttachment {
    file: File,
    record: StoredDraftAttachment,
}

/// Notes what identifies each file the user chose.
pub(super) fn identify(files: &[UserFile]) -> Result<Vec<StoredDraftAttachment>, AttachmentError> {
    let records: Vec<_> = files.iter().map(identify_one).collect::<Result<_, _>>()?;
    check_total(&records)?;

    Ok(records)
}

fn identify_one(selected: &UserFile) -> Result<StoredDraftAttachment, AttachmentError> {
    let media_type = selected.media_type();

    if !media_type.is_empty() && !is_media_type(media_type) {
        return Err(AttachmentError::refused("Attachment media type is invalid"));
    }

    let unauthorized = || AttachmentError::refused("Could not authorize the selected attachment");
    // The dialog can hand over a link, which is followed once, here.
    let path = canonicalize(selected.path()).map_err(|_| unauthorized())?;
    let file = open_in_place(&path).map_err(|_| unauthorized())?;

    if !file.metadata().is_ok_and(|metadata| metadata.is_file()) {
        return Err(AttachmentError::refused(
            "Only regular files can be attached",
        ));
    }

    let identity = Identity::of(&file).map_err(|_| unauthorized())?;

    Ok(StoredDraftAttachment {
        birthtime_ms: identity.birthtime_ms,
        content_id: None,
        device: identity.device,
        filename: path
            .file_name()
            .map_or_else(|| "attachment".into(), |name| name.to_string_lossy())
            .into_owned(),
        id: Uuid::new_v4().to_string(),
        inode: identity.inode,
        is_app_owned: false,
        media_type: if media_type.is_empty() {
            "application/octet-stream".to_owned()
        } else {
            media_type.to_owned()
        },
        mtime_ms: identity.mtime_ms,
        path: path.to_str().ok_or_else(unauthorized)?.to_owned(),
        size: identity.size,
    })
}

pub(super) fn check_total(records: &[StoredDraftAttachment]) -> Result<(), AttachmentError> {
    if exceeds_limit(records) {
        return Err(AttachmentError::refused(
            "Attachments can total up to 25 MB",
        ));
    }

    Ok(())
}

/// Whether these are more than one message may carry.
pub(crate) fn exceeds_limit(records: &[StoredDraftAttachment]) -> bool {
    total_size(records) > MAX_OUTGOING_ATTACHMENT_BYTES
}

pub(super) fn total_size<'a>(records: impl IntoIterator<Item = &'a StoredDraftAttachment>) -> u64 {
    records
        .into_iter()
        .fold(0, |total, record| total.saturating_add(record.size))
}

/// Reads stored attachments to send them. All are opened before any is read, so that a missing
/// one is found first.
pub fn load_all(
    records: Vec<StoredDraftAttachment>,
) -> Result<Vec<OutgoingAttachment>, AttachmentError> {
    let opened: Vec<_> = records
        .into_iter()
        .map(OpenedAttachment::open)
        .collect::<Result<_, _>>()?;

    opened.into_iter().map(OpenedAttachment::read).collect()
}

impl OpenedAttachment {
    pub(super) fn open(record: StoredDraftAttachment) -> Result<Self, AttachmentError> {
        let changed =
            || AttachmentError::refused(format!("Could not read attachment: {}", record.filename));
        let file = open_in_place(Path::new(&record.path)).map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => AttachmentError::Missing,
            _ => changed(),
        })?;

        if !is_still(&file, &record)? {
            return Err(changed());
        }

        Ok(Self { file, record })
    }

    /// Reads the open file, wherever its path now leads, if it still is as it was.
    pub(super) fn read(mut self) -> Result<OutgoingAttachment, AttachmentError> {
        let size = self.record.size;
        let mut bytes = Vec::with_capacity(usize::try_from(size).unwrap_or_default());
        // One byte more than expected shows that it grew.
        (&mut self.file)
            .take(size.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(|_| AttachmentError::Unavailable)?;

        if bytes.len() as u64 != size || !is_still(&self.file, &self.record)? {
            return Err(AttachmentError::refused(format!(
                "Attachment changed while sending: {}",
                self.record.filename
            )));
        }

        Ok(OutgoingAttachment {
            bytes: bytes.into(),
            content_id: self.record.content_id.map(|id| id.as_str().to_owned()),
            filename: self.record.filename,
            media_type: self.record.media_type,
        })
    }
}

/// Whether the open file is the one described, unchanged.
fn is_still(file: &File, record: &StoredDraftAttachment) -> Result<bool, AttachmentError> {
    let is_file = file.metadata().map(|metadata| metadata.is_file());
    let identity = Identity::of(file).map_err(|_| AttachmentError::Unavailable)?;

    Ok(is_file.unwrap_or(false) && identity.is_that_of(record))
}

/// What tells a file apart from another put in its place, and from itself after a change.
#[derive(PartialEq)]
pub(super) struct Identity {
    pub birthtime_ms: f64,
    pub device: String,
    pub inode: String,
    pub mtime_ms: f64,
    pub size: u64,
}

impl Identity {
    pub fn of(file: &File) -> io::Result<Self> {
        let metadata = file.metadata()?;
        let FileId { device, inode } = FileId::of(file)?;

        Ok(Self {
            birthtime_ms: metadata.created().map_or(0.0, milliseconds),
            device,
            inode,
            mtime_ms: metadata.modified().map_or(0.0, milliseconds),
            size: metadata.len(),
        })
    }

    fn is_that_of(&self, record: &StoredDraftAttachment) -> bool {
        *self
            == Self {
                birthtime_ms: record.birthtime_ms,
                device: record.device.clone(),
                inode: record.inode.clone(),
                mtime_ms: record.mtime_ms,
                size: record.size,
            }
    }
}

/// Exactly the number Node gives for the same time: drafts of the TypeScript app hold it, and it
/// is compared for equality. A time before 1970 cannot be stored, so all of them are 0.
#[allow(
    clippy::cast_precision_loss,
    reason = "seconds stay far below the 53 bits a float holds"
)]
fn milliseconds(time: SystemTime) -> f64 {
    time.duration_since(UNIX_EPOCH).map_or(0.0, |since| {
        since.as_secs() as f64 * 1000.0 + f64::from(since.subsec_nanos()) / 1e6
    })
}
