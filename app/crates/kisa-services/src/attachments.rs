//! Opening and saving the attachments of received mail.

use std::io::{self, Write};
use std::path::Path;
use std::sync::Arc;

use kisa_contracts::{
    AccountId, AttachmentPreview, AttachmentPreviewService, AttachmentRequest, AttachmentSummary,
    Done, EpochMs, PreviewKind, Reply, SaveFileDialog, SaveOutcome, ShellPort, UserError, WindowId,
    fallback,
};
use kisa_db::{Clock, Db};
use kisa_engine::Engine;
use kisa_files::private_file;
use kisa_shared::attachment::attachment_preview_kind;
use kisa_store::reads::read_attachment;
use tokio::runtime::Handle;
use tokio::sync::OnceCell;

use crate::notifications::answer;

const MAX_BYTES: u64 = 50_000_000;
const TOO_LARGE: &str = "This attachment is too large to open";
const NOT_CHOSEN: &str = "Could not choose where to save attachment";

/// Clones are the same service.
#[derive(Clone)]
pub struct Attachments(Arc<Inner>);

struct Inner {
    clock: Clock,
    db: Db,
    engine: Engine,
    runtime: Handle,
    shell: Arc<dyn ShellPort>,
}

/// An attachment that is known to be in a message.
struct Found {
    account_id: AccountId,
    summary: AttachmentSummary,
    section: String,
}

impl Attachments {
    pub fn new(engine: Engine, db: Db, shell: Arc<dyn ShellPort>, clock: Clock) -> Self {
        Self(Arc::new(Inner {
            clock,
            db,
            engine,
            runtime: Handle::current(),
            shell,
        }))
    }

    /// Opens a window that shows the attachment. The window downloads it.
    pub async fn open_preview(&self, request: AttachmentRequest) -> Reply<()> {
        let found = self.find(request).await?;
        let summary = &found.summary;
        let kind = attachment_preview_kind(&summary.filename, &summary.media_type)
            .ok_or("This attachment cannot be previewed")?;
        let title = summary.filename.clone();
        let preview = Arc::new(Preview(Arc::new(Shown {
            attachments: self.clone(),
            found,
            kind,
            loaded: OnceCell::new(),
        })));

        answer(|done| self.0.shell.open_attachment_preview(title, preview, done))
            .await
            .unwrap_or_else(|| Err(fallback::OPEN_ATTACHMENT_PREVIEW.into()))
    }

    /// Asks where to, and only then downloads the attachment.
    pub async fn save(&self, owner: WindowId, request: AttachmentRequest) -> Reply<SaveOutcome> {
        let found = self.find(request).await?;

        self.save_as(owner, &found.summary.filename, async || {
            self.download(&found).await
        })
        .await
    }

    async fn find(&self, request: AttachmentRequest) -> Reply<Found> {
        // An attachment is addressed by its part number, which the UI has as both ids.
        let section = request
            .part_id
            .unwrap_or_else(|| request.attachment_id.into());
        let summary = read_attachment(
            &self.0.db,
            &request.account_id,
            &request.message_id,
            &section,
        )
        .await
        .map_err(|error| error.what)?
        .ok_or("This attachment is not available yet")?;

        if summary.size > MAX_BYTES {
            return Err(TOO_LARGE.into());
        }

        Ok(Found {
            account_id: request.account_id,
            summary,
            section,
        })
    }

    async fn download(&self, found: &Found) -> Reply<Arc<[u8]>> {
        let attachment = self
            .0
            .engine
            .load_attachment(
                &found.account_id,
                found.summary.message_id.clone(),
                found.section.clone(),
            )
            .await
            .map_err(|error| {
                tracing::warn!(%error, "an attachment was not downloaded");

                UserError::from(fallback::ATTACHMENT_PREVIEW_LOAD)
            })?;

        // Its message said how large it is, which a sender can get wrong.
        if attachment.bytes.len() as u64 > MAX_BYTES {
            return Err(TOO_LARGE.into());
        }

        Ok(attachment.bytes.into())
    }

    async fn save_as(
        &self,
        owner: WindowId,
        filename: &str,
        load: impl AsyncFnOnce() -> Reply<Arc<[u8]>>,
    ) -> Reply<SaveOutcome> {
        let dialog = SaveFileDialog {
            title: "Save attachment".to_owned(),
            default_name: filename.to_owned(),
            filters: Vec::new(),
            parent: Some(owner),
        };
        let chosen = answer(|done| self.0.shell.choose_save_path(dialog, done))
            .await
            .and_then(Result::ok)
            .ok_or(NOT_CHOSEN)?;
        let Some(path) = chosen else {
            return Ok(SaveOutcome::Cancelled);
        };

        let bytes = load().await?;
        let now = (self.0.clock)();

        tokio::task::spawn_blocking(move || save_file(&path, &bytes, now))
            .await
            .map_err(io::Error::other)
            .flatten()
            .map_err(|_| fallback::SAVE_ATTACHMENT)?;

        Ok(SaveOutcome::Saved)
    }
}

/// What a preview window can do, which is this one attachment.
struct Preview(Arc<Shown>);

struct Shown {
    attachments: Attachments,
    found: Found,
    kind: PreviewKind,
    /// Downloaded once, for showing and saving.
    loaded: OnceCell<Arc<[u8]>>,
}

impl Shown {
    async fn bytes(&self) -> Reply<Arc<[u8]>> {
        self.loaded
            .get_or_try_init(|| self.attachments.download(&self.found))
            .await
            .cloned()
    }
}

impl AttachmentPreviewService for Preview {
    fn load(&self, done: Done<AttachmentPreview>) {
        let shown = Arc::clone(&self.0);

        self.0.attachments.0.runtime.spawn(async move {
            done(shown.bytes().await.map(|bytes| AttachmentPreview {
                bytes,
                filename: shown.found.summary.filename.clone(),
                kind: shown.kind,
                media_type: shown.found.summary.media_type.clone(),
            }));
        });
    }

    fn save(&self, owner: WindowId, done: Done<SaveOutcome>) {
        let shown = Arc::clone(&self.0);

        self.0.attachments.0.runtime.spawn(async move {
            let filename = &shown.found.summary.filename;

            done(
                shown
                    .attachments
                    .save_as(owner, filename, async || shown.bytes().await)
                    .await,
            );
        });
    }
}

fn save_file(path: &Path, bytes: &[u8], now: EpochMs) -> io::Result<()> {
    // Only the user can read what they saved.
    private_file()
        .create(true)
        .truncate(true)
        .open(path)?
        .write_all(bytes)?;

    // The file is saved. A volume that cannot hold the mark does not undo that.
    if mark_as_downloaded(path, now).is_err() {
        tracing::warn!("Could not mark a saved attachment as downloaded");
    }

    Ok(())
}

/// Marks a file the way a browser marks a download, so that the system checks it before it opens:
/// it came from whoever sent the message, and the user did not make it.
#[cfg(target_os = "macos")]
fn mark_as_downloaded(path: &Path, now: EpochMs) -> io::Result<()> {
    let mark = format!("0081;{:x};Kisa;", now / 1000);

    xattr::set(path, "com.apple.quarantine", mark.as_bytes())
}

/// The same, for SmartScreen and Office's Protected View. Zone 3 is the internet.
#[cfg(windows)]
fn mark_as_downloaded(path: &Path, _: EpochMs) -> io::Result<()> {
    let mut mark = path.as_os_str().to_owned();
    mark.push(":Zone.Identifier");

    std::fs::write(mark, "[ZoneTransfer]\r\nZoneId=3\r\n")
}

/// Linux has no such mark that desktops honour.
#[cfg(not(any(target_os = "macos", windows)))]
#[allow(clippy::unnecessary_wraps, reason = "elsewhere it can fail")]
fn mark_as_downloaded(_: &Path, _: EpochMs) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_file_is_the_users_alone_and_marked_as_downloaded() {
        let directory = tempfile::tempdir().expect("a directory");
        let path = directory.path().join("invoice.pdf");

        save_file(&path, b"%PDF-1.7 and more", 1_800_000_000_000).expect("saved");
        save_file(&path, b"%PDF-1.7", 1_800_000_000_000).expect("replaced");

        assert_eq!(std::fs::read(&path).expect("readable"), b"%PDF-1.7");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;

            let mode = std::fs::metadata(&path)
                .expect("there")
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        #[cfg(target_os = "macos")]
        assert_eq!(
            xattr::get(&path, "com.apple.quarantine").expect("readable"),
            Some(b"0081;6b49d200;Kisa;".to_vec())
        );
        #[cfg(windows)]
        assert!(
            std::fs::read_to_string(format!("{}:Zone.Identifier", path.display()))
                .expect("readable")
                .contains("ZoneId=3")
        );
    }
}
