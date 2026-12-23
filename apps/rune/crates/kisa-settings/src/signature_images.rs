//! Images in signatures: uploads, the stored pictures and what a saved signature refers to.

mod picture;
mod staging;

use std::fs;
use std::num::NonZeroU32;
use std::sync::Arc;

use kisa_contracts::{
    AccountId, ContentId, EmailSignature, Reply, SignatureAssetId, SignatureImage,
    SignatureImageSource, SignaturePreview, SignatureStageId, SignatureVariant,
    StagedSignatureImage, UserFile, WindowId, fallback,
};
use kisa_db::Db;
use kisa_db::rusqlite::{self, OptionalExtension, Transaction, params};
use kisa_store::sql::{Id, execute};
use kisa_text::filename::sanitize_attachment_filename;
use tokio::time::Instant;
use uuid::Uuid;

use self::picture::Rendered;
use self::staging::{Staged, Staging};
use crate::store_failure;

const PNG: &str = "image/png";
const GONE: &str = "Signature image is no longer available";
const EXPIRED: &str = "The selected image expired; please choose it again";
const UNREADABLE: &str = "Could not read the selected image";

pub(crate) struct SignatureImages {
    db: Db,
    staging: Staging,
}

/// A picture to insert with the signature that shows it.
pub(crate) struct NewImage {
    asset_id: SignatureAssetId,
    content_id: ContentId,
    filename: String,
    rendered: Rendered,
    source: Arc<[u8]>,
}

/// A signature's image, ready to save.
pub(crate) struct PreparedImage {
    pub image: SignatureImage,
    /// `None` when the stored picture stays as it is.
    pub new: Option<NewImage>,
    /// The upload this used up once it is saved.
    pub stage_id: Option<SignatureStageId>,
}

struct StoredImage {
    content_id: ContentId,
    filename: String,
    height: NonZeroU32,
    source: Vec<u8>,
    width: NonZeroU32,
}

impl SignatureImages {
    pub fn new(db: Db) -> Self {
        Self {
            db,
            staging: Staging::default(),
        }
    }

    pub fn release(&self, window: WindowId) {
        self.staging.release(window);
    }

    pub fn forget_staged(&self, id: &SignatureStageId) {
        self.staging.remove(id);
    }

    /// Reads and converts a file the user chose, and keeps it for the window until it is saved.
    pub async fn stage(&self, owner: WindowId, file: UserFile) -> Reply<StagedSignatureImage> {
        let filename = file
            .path()
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let source = off_thread(fallback::STAGE_SIGNATURE_IMAGE, move || {
            let about = fs::metadata(file.path()).map_err(|_| UNREADABLE)?;

            if !about.is_file() {
                return Err("Select an image file");
            }

            if about.len() == 0 || about.len() > picture::MAX_UPLOAD_BYTES {
                return Err(picture::WRONG_SIZE);
            }

            picture::normalize(&fs::read(file.path()).map_err(|_| UNREADABLE)?)
        })
        .await?;
        let id = SignatureStageId::new(Uuid::new_v4().to_string()).expect("a UUID is not empty");
        let bytes: Arc<[u8]> = source.bytes.into();
        self.staging.add(Staged {
            id: id.clone(),
            owner,
            filename: sanitize_attachment_filename(&filename),
            source: Arc::clone(&bytes),
            at: Instant::now(),
        });

        Ok(StagedSignatureImage {
            media_type: PNG.to_owned(),
            natural_height: source.height,
            natural_width: source.width,
            preview_bytes: bytes,
            stage_id: id,
        })
    }

    pub async fn preview(
        &self,
        account_id: AccountId,
        asset_id: SignatureAssetId,
        variant: SignatureVariant,
    ) -> Reply<SignaturePreview> {
        let column = match variant {
            SignatureVariant::Rendered => "rendered_data",
            SignatureVariant::Source => "source_data",
        };
        let (bytes, stored_type, width, height) = self
            .db
            .read(fallback::LOAD_SIGNATURE_IMAGE_PREVIEW, move |connection| {
                connection
                    .prepare_cached(&format!(
                        "SELECT {column}, media_type, width, height FROM signature_images
                         WHERE account_email = ?1 AND id = ?2"
                    ))?
                    .query_row([account_id.as_str(), asset_id.as_str()], |row| {
                        Ok((
                            row.get::<_, Vec<u8>>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, NonZeroU32>(2)?,
                            row.get::<_, NonZeroU32>(3)?,
                        ))
                    })
                    .optional()
            })
            .await
            .map_err(store_failure)?
            .ok_or(GONE)?;

        // The stored type and size are the rendered picture's.
        let (media_type, width, height) = match variant {
            SignatureVariant::Rendered => (stored_type, width, height),
            SignatureVariant::Source => {
                let (width, height) =
                    picture::size(&bytes).ok_or("Could not read the signature image")?;
                (PNG.to_owned(), width, height)
            }
        };

        Ok(SignaturePreview {
            bytes: bytes.into(),
            height,
            media_type,
            width,
        })
    }

    /// Finds the picture a signature is to show and draws it, before the transaction that saves
    /// both, so that drawing never holds up the database.
    ///
    /// A new or changed picture gets a new id. Drafts and scheduled mail that show the old one keep
    /// it.
    pub async fn prepare(
        &self,
        owner: WindowId,
        account_id: &AccountId,
        image: SignatureImage,
        source: Option<SignatureImageSource>,
    ) -> Reply<PreparedImage> {
        let source = source.unwrap_or_else(|| SignatureImageSource::Existing {
            asset_id: image.asset_id.clone(),
        });

        let (filename, bytes, stage_id) = match source {
            SignatureImageSource::Staged { stage_id } => {
                let staged = self.staging.get(owner, &stage_id).ok_or(EXPIRED)?;

                (
                    staged.filename.clone(),
                    Arc::clone(&staged.source),
                    Some(stage_id),
                )
            }
            SignatureImageSource::Copy {
                asset_id,
                source_account_id,
            } => {
                let (stored, _) = self.load(source_account_id, asset_id).await?;

                (stored.filename, stored.source.into(), None)
            }
            SignatureImageSource::Existing { asset_id } => {
                let (stored, shown) = self.load(account_id.clone(), asset_id.clone()).await?;

                if shown.is_some_and(|shown| {
                    shown.asset_id == asset_id
                        && shown.frame == image.frame
                        && shown.size == image.size
                }) {
                    return Ok(PreparedImage {
                        image: SignatureImage {
                            asset_id,
                            content_id: stored.content_id,
                            height: stored.height,
                            width: stored.width,
                            ..image
                        },
                        new: None,
                        stage_id: None,
                    });
                }

                (stored.filename, stored.source.into(), None)
            }
        };

        let (frame, size) = (image.frame, image.size);
        let drawn_from = Arc::clone(&bytes);
        let rendered = off_thread("Could not prepare the signature image", move || {
            picture::render(&drawn_from, frame, size)
        })
        .await?;
        let id = Uuid::new_v4();
        let asset_id = SignatureAssetId::new(id.to_string()).expect("a UUID is not empty");
        let content_id = ContentId::new(format!("{id}@signature.kisa.email"))
            .map_err(|_| fallback::UPDATE_ACCOUNT_SETTINGS)?;

        Ok(PreparedImage {
            image: SignatureImage {
                asset_id: asset_id.clone(),
                content_id: content_id.clone(),
                height: rendered.height,
                width: rendered.width,
                ..image
            },
            new: Some(NewImage {
                filename: with_extension(&filename, rendered.extension()),
                asset_id,
                content_id,
                rendered,
                source: bytes,
            }),
            stage_id,
        })
    }

    /// A stored picture, and the image the same account's signature shows now.
    async fn load(
        &self,
        account_id: AccountId,
        asset_id: SignatureAssetId,
    ) -> Reply<(StoredImage, Option<SignatureImage>)> {
        self.db
            .read(fallback::LOAD_SIGNATURE_IMAGE_PREVIEW, move |connection| {
                let stored = connection
                    .prepare_cached(
                        "SELECT content_id, filename, height, source_data, width
                         FROM signature_images WHERE account_email = ?1 AND id = ?2",
                    )?
                    .query_row([account_id.as_str(), asset_id.as_str()], |row| {
                        let Id(content_id) = row.get(0)?;

                        Ok(StoredImage {
                            content_id,
                            filename: row.get(1)?,
                            height: row.get(2)?,
                            source: row.get(3)?,
                            width: row.get(4)?,
                        })
                    })
                    .optional()?;
                let signature: Option<String> = connection
                    .prepare_cached(
                        "SELECT email_signature FROM account_settings WHERE account_email = ?1",
                    )?
                    .query_row([account_id.as_str()], |row| row.get(0))
                    .optional()?;
                let shown =
                    signature.and_then(|json| match EmailSignature::from_stored_json(&json) {
                        EmailSignature::Structured(signature) => signature.image,
                        EmailSignature::Freeform(_) => None,
                    });

                Ok(stored.map(|stored| (stored, shown)))
            })
            .await
            .map_err(store_failure)?
            .ok_or_else(|| GONE.into())
    }
}

impl NewImage {
    pub fn insert(
        &self,
        transaction: &Transaction<'_>,
        account_id: &AccountId,
        now: i64,
    ) -> rusqlite::Result<()> {
        execute(
            transaction,
            "INSERT INTO signature_images (account_email, content_id, created_at, filename, height,
               id, media_type, rendered_data, size, source_data, width)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                account_id.as_str(),
                self.content_id.as_str(),
                now,
                self.filename,
                self.rendered.height,
                self.asset_id.as_str(),
                self.rendered.media_type,
                self.rendered.bytes,
                self.rendered.bytes.len() as i64,
                &*self.source,
                self.rendered.width,
            ],
        )
        .map(drop)
    }
}

fn with_extension(filename: &str, extension: &str) -> String {
    let safe = sanitize_attachment_filename(filename);
    let stem = match safe.rsplit_once('.') {
        Some((stem, rest)) if !rest.is_empty() => stem,
        _ => &safe,
    };
    let stem = if stem.is_empty() { "signature" } else { stem };

    format!("{stem}.{extension}")
}

/// Runs slow work on a thread that may block. `what` is said if it panics, which a decoder could
/// on a damaged file.
async fn off_thread<T: Send + 'static>(
    what: &'static str,
    work: impl FnOnce() -> Result<T, &'static str> + Send + 'static,
) -> Reply<T> {
    match tokio::task::spawn_blocking(work).await {
        Ok(result) => result.map_err(Into::into),
        Err(_) => Err(what.into()),
    }
}
