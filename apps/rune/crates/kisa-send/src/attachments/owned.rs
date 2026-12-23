//! Kisa's own copies of what saved drafts and scheduled messages attach, so that they can be sent
//! after the user has moved, changed or deleted the original.
//!
//! They live in `attachments/drafts/<hash of the draft's id>/<random name>`, readable by the user
//! alone. Nothing outside that shape is ever deleted, whatever a stored path says.

use std::collections::HashSet;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use kisa_contracts::DraftId;
use kisa_files::{canonicalize, create_private_dir, open_in_place, private_file};
use kisa_store::drafts::StoredDraftAttachment;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::AttachmentError;
use super::files::{Identity, OpenedAttachment};

pub struct OwnedAttachments {
    root: PathBuf,
}

/// A draft's attachments once all of them are Kisa's copies.
#[derive(Debug)]
pub struct Adoption {
    pub attachments: Vec<StoredDraftAttachment>,
    /// Those copied now, to be deleted again if the draft is not saved after all.
    pub created: Vec<StoredDraftAttachment>,
}

impl OwnedAttachments {
    pub fn new(app_data: &Path) -> Self {
        Self {
            root: app_data.join("attachments/drafts"),
        }
    }

    /// Copies what the draft does not own yet: all of it or, if any fails, nothing.
    pub fn adopt(
        &self,
        draft: &DraftId,
        attachments: Vec<StoredDraftAttachment>,
    ) -> Result<Adoption, AttachmentError> {
        let directory = self.canonical_root()?.join(directory_name(draft));
        let mut adoption = Adoption {
            attachments: Vec::with_capacity(attachments.len()),
            created: Vec::new(),
        };

        for attachment in attachments {
            let is_owned = attachment.is_app_owned
                && is_copy_name(Path::new(&attachment.path))
                && Path::new(&attachment.path).parent() == Some(&directory);

            if is_owned {
                adoption.attachments.push(attachment);
                continue;
            }

            match self.copy(draft, attachment) {
                Ok(copy) => {
                    adoption.created.push(copy.clone());
                    adoption.attachments.push(copy);
                }
                Err(error) => {
                    self.delete(&adoption.created);
                    return Err(error);
                }
            }
        }

        Ok(adoption)
    }

    /// Deletes these copies. Files that are not Kisa's are left alone.
    pub fn delete(&self, attachments: &[StoredDraftAttachment]) {
        self.clean_up(|root| {
            let mut directories = HashSet::new();

            for path in attachments
                .iter()
                .filter_map(|attachment| owned_path(attachment, root))
            {
                remove_file(path)?;
                directories.extend(path.parent());
            }

            directories.into_iter().try_for_each(remove_if_empty)
        });
    }

    /// Deletes the copies a draft had before and has no more.
    pub fn delete_not_retained(
        &self,
        previous: &[StoredDraftAttachment],
        retained: &[StoredDraftAttachment],
    ) {
        let retained: HashSet<_> = retained.iter().map(|attachment| &attachment.path).collect();
        let gone: Vec<_> = previous
            .iter()
            .filter(|attachment| !retained.contains(&attachment.path))
            .cloned()
            .collect();

        self.delete(&gone);
    }

    pub fn delete_draft(&self, draft: &DraftId) {
        self.clean_up(|root| {
            let directory = root.join(directory_name(draft));

            delete_files(&directory, |_| true)
        });
    }

    /// Deletes every copy that no draft or scheduled message has, as a crash can leave some.
    pub fn delete_orphans(&self, referenced: &[StoredDraftAttachment]) {
        self.clean_up(|root| {
            let retained: HashSet<_> = referenced
                .iter()
                .filter_map(|attachment| owned_path(attachment, root))
                .collect();

            for (directory, kind) in entries(root)? {
                if kind.is_dir() && is_directory_name(&directory) {
                    delete_files(&directory, |file| !retained.contains(file))?;
                }
            }

            Ok(())
        });
    }

    fn copy(
        &self,
        draft: &DraftId,
        attachment: StoredDraftAttachment,
    ) -> Result<StoredDraftAttachment, AttachmentError> {
        let content = OpenedAttachment::open(attachment.clone())?.read()?;

        self.write_copy(draft, attachment, &content.bytes)
            .map_err(|_| AttachmentError::Unavailable)
    }

    fn write_copy(
        &self,
        draft: &DraftId,
        source: StoredDraftAttachment,
        bytes: &[u8],
    ) -> io::Result<StoredDraftAttachment> {
        create_private_dir(&self.root)?;
        let directory = canonicalize(&self.root)?.join(directory_name(draft));
        create_private_dir(&directory)?;

        let temporary = directory.join(format!(".{}.tmp", Uuid::new_v4()));
        let target = directory.join(Uuid::new_v4().to_string());
        let write = || {
            let mut file = private_file().create_new(true).open(&temporary)?;
            file.write_all(bytes)?;
            file.sync_all()?;
            // Windows does not rename a file that is open.
            drop(file);
            fs::rename(&temporary, &target)?;

            Identity::of(&open_in_place(&target)?)
        };
        let identity = write().inspect_err(|_: &io::Error| {
            // Only one of them can be there.
            let _ = fs::remove_file(&temporary);
            let _ = fs::remove_file(&target);
        })?;
        let path = target
            .into_os_string()
            .into_string()
            .map_err(|_| io::ErrorKind::InvalidFilename)?;

        Ok(StoredDraftAttachment {
            birthtime_ms: identity.birthtime_ms,
            device: identity.device,
            inode: identity.inode,
            is_app_owned: true,
            mtime_ms: identity.mtime_ms,
            path,
            size: identity.size,
            ..source
        })
    }

    /// A copy left behind costs only space until [`Self::delete_orphans`] at the next start, so no
    /// clean-up makes what it follows fail.
    fn clean_up(&self, delete: impl FnOnce(&Path) -> io::Result<()>) {
        let cleaned = self
            .canonical_root()
            .map_err(|_| io::ErrorKind::Other.into())
            .and_then(|root| delete(&root));

        if cleaned.is_err() {
            tracing::warn!("Could not clean up draft attachment storage");
        }
    }

    /// Stored paths are canonical, and so must be what they are compared with.
    fn canonical_root(&self) -> Result<PathBuf, AttachmentError> {
        match canonicalize(&self.root) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(self.root.clone()),
            root => root.map_err(|_| AttachmentError::Unavailable),
        }
    }
}

/// The path, if it is one that [`OwnedAttachments`] makes.
fn owned_path<'a>(attachment: &'a StoredDraftAttachment, root: &Path) -> Option<&'a Path> {
    let path = Path::new(&attachment.path);
    let directory = path.parent()?;
    let is_owned = attachment.is_app_owned
        && directory.parent() == Some(root)
        && is_directory_name(directory)
        && is_copy_name(path);

    is_owned.then_some(path)
}

fn directory_name(draft: &DraftId) -> String {
    use std::fmt::Write as _;

    let mut name = String::with_capacity(64);
    for byte in Sha256::digest(draft.as_str()) {
        let _ = write!(name, "{byte:02x}");
    }

    name
}

fn is_directory_name(path: &Path) -> bool {
    has_name(path, 64, |byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn is_copy_name(path: &Path) -> bool {
    has_name(
        path,
        36,
        |byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f' | b'-'),
    )
}

fn has_name(path: &Path, length: usize, is_allowed: impl Fn(u8) -> bool) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.len() == length && name.bytes().all(is_allowed))
}

/// Deletes the files `is_gone` picks, and then the directory if nothing is left in it.
fn delete_files(directory: &Path, is_gone: impl Fn(&Path) -> bool) -> io::Result<()> {
    for (path, kind) in entries(directory)? {
        if !kind.is_dir() && is_gone(&path) {
            remove_file(&path)?;
        }
    }

    remove_if_empty(directory)
}

fn entries(directory: &Path) -> io::Result<Vec<(PathBuf, fs::FileType)>> {
    let entries = match fs::read_dir(directory) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?,
    };

    entries
        .map(|entry| {
            let entry = entry?;
            Ok((entry.path(), entry.file_type()?))
        })
        .collect()
}

fn remove_file(path: &Path) -> io::Result<()> {
    ignoring(fs::remove_file(path), &[io::ErrorKind::NotFound])
}

fn remove_if_empty(directory: &Path) -> io::Result<()> {
    ignoring(
        fs::remove_dir(directory),
        &[io::ErrorKind::NotFound, io::ErrorKind::DirectoryNotEmpty],
    )
}

fn ignoring(result: io::Result<()>, kinds: &[io::ErrorKind]) -> io::Result<()> {
    match result {
        Err(error) if kinds.contains(&error.kind()) => Ok(()),
        result => result,
    }
}
