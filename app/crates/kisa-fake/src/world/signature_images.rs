//! Images in signatures. The fake keeps what was uploaded and works out the size it is shown at,
//! but does not redraw it in its frame as the real service does.

use std::fs;
use std::io::Cursor;
use std::num::NonZeroU32;
use std::sync::Arc;

use image::{ImageFormat, ImageReader};
use kisa_contracts::{
    AccountId, ContentId, Reply, SignatureAssetId, SignatureImage, SignatureImageSource,
    SignaturePreview, SignatureSnapshot, SignatureStageId, SignatureVariant, StagedSignatureImage,
    UserFile, WindowId, fallback,
};
use kisa_shared::signature::signature_image_size;

use super::FakeWorld;
use super::attachments::OutgoingFile;

const MAX_UPLOAD_BYTES: u64 = 10 * 1024 * 1024;
const NOT_AN_IMAGE: &str = "Use a PNG, JPEG, WebP, GIF, or SVG image";
const GONE: &str = "Signature image is no longer available";
/// What an SVG without a readable size counts as.
const SVG_SIDE: NonZeroU32 = NonZeroU32::new(256).expect("256 is not zero");

#[derive(Clone)]
struct Picture {
    bytes: Arc<[u8]>,
    height: NonZeroU32,
    media_type: String,
    width: NonZeroU32,
}

struct Stored {
    account_id: AccountId,
    id: SignatureAssetId,
    /// The size it is shown at.
    shown: (NonZeroU32, NonZeroU32),
    picture: Picture,
}

struct Staged {
    id: SignatureStageId,
    owner: WindowId,
    picture: Picture,
}

#[derive(Default)]
pub(crate) struct SignatureImages {
    staged: Vec<Staged>,
    stored: Vec<Stored>,
}

impl SignatureImages {
    pub fn release(&mut self, window: WindowId) {
        self.staged.retain(|staged| staged.owner != window);
    }

    pub fn forget(&mut self, account_id: &AccountId) {
        self.stored
            .retain(|stored| stored.account_id != *account_id);
    }

    fn find(&self, account_id: &AccountId, id: &SignatureAssetId) -> Reply<&Stored> {
        self.stored
            .iter()
            .find(|stored| stored.account_id == *account_id && stored.id == *id)
            .ok_or_else(|| GONE.into())
    }
}

fn read_picture(bytes: Vec<u8>) -> Reply<Picture> {
    let start = &bytes[..bytes.len().min(1024)];

    if String::from_utf8_lossy(start).contains("<svg") {
        return Ok(Picture {
            bytes: bytes.into(),
            height: SVG_SIDE,
            media_type: "image/svg+xml".to_owned(),
            width: SVG_SIDE,
        });
    }

    let reader = ImageReader::new(Cursor::new(&bytes))
        .with_guessed_format()
        .map_err(|_| NOT_AN_IMAGE)?;
    let media_type = reader
        .format()
        .filter(|format| {
            matches!(
                format,
                ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP | ImageFormat::Gif
            )
        })
        .ok_or(NOT_AN_IMAGE)?
        .to_mime_type()
        .to_owned();
    let (width, height) = reader.into_dimensions().map_err(|_| NOT_AN_IMAGE)?;

    Ok(Picture {
        height: NonZeroU32::new(height).ok_or(NOT_AN_IMAGE)?,
        media_type,
        width: NonZeroU32::new(width).ok_or(NOT_AN_IMAGE)?,
        bytes: bytes.into(),
    })
}

impl FakeWorld {
    pub fn stage_signature_image(
        &mut self,
        owner: WindowId,
        file: &UserFile,
    ) -> Reply<StagedSignatureImage> {
        self.enter(owner, fallback::SIGNATURE_IMAGE_UPLOAD_UNAVAILABLE)?;
        let size = fs::metadata(file.path())
            .map_err(|_| fallback::STAGE_SIGNATURE_IMAGE)?
            .len();

        if size == 0 || size > MAX_UPLOAD_BYTES {
            return Err("Choose an image up to 10 MB".into());
        }

        let bytes = fs::read(file.path()).map_err(|_| fallback::STAGE_SIGNATURE_IMAGE)?;
        let picture = read_picture(bytes)?;
        let id = SignatureStageId::new(self.next_id("stage")).expect("a counted id");
        self.signature_images.staged.push(Staged {
            id: id.clone(),
            owner,
            picture: picture.clone(),
        });

        Ok(StagedSignatureImage {
            media_type: picture.media_type,
            natural_height: picture.height,
            natural_width: picture.width,
            preview_bytes: picture.bytes,
            stage_id: id,
        })
    }

    pub fn signature_image_preview(
        &self,
        account_id: &AccountId,
        id: &SignatureAssetId,
        variant: SignatureVariant,
    ) -> Reply<SignaturePreview> {
        let stored = self.signature_images.find(account_id, id)?;
        let picture = &stored.picture;
        let (width, height) = match variant {
            SignatureVariant::Rendered => stored.shown,
            SignatureVariant::Source => (picture.width, picture.height),
        };

        Ok(SignaturePreview {
            bytes: Arc::clone(&picture.bytes),
            height,
            media_type: picture.media_type.clone(),
            width,
        })
    }

    /// Stores the image a signature shows and returns how the signature refers to it. A changed or
    /// copied image gets a new id, so drafts that show the old one keep it.
    pub(super) fn save_signature_image(
        &mut self,
        owner: WindowId,
        account_id: &AccountId,
        image: SignatureImage,
        source: Option<SignatureImageSource>,
    ) -> Reply<SignatureImage> {
        let source = source.unwrap_or(SignatureImageSource::Existing {
            asset_id: image.asset_id.clone(),
        });
        let picture = match source {
            SignatureImageSource::Staged { stage_id } => {
                let staged = self
                    .signature_images
                    .staged
                    .iter()
                    .position(|staged| staged.owner == owner && staged.id == stage_id)
                    .ok_or("The selected image expired; please choose it again")?;
                self.signature_images.staged.remove(staged).picture
            }
            SignatureImageSource::Existing { asset_id } => {
                let stored = self.signature_images.find(account_id, &asset_id)?;
                let (width, height) = stored.shown;
                let shown = shown_size(&stored.picture, &image);

                if shown == stored.shown {
                    return Ok(SignatureImage {
                        content_id: content_id(&asset_id),
                        asset_id,
                        height,
                        width,
                        ..image
                    });
                }

                stored.picture.clone()
            }
            SignatureImageSource::Copy {
                asset_id,
                source_account_id,
            } => self
                .signature_images
                .find(&source_account_id, &asset_id)?
                .picture
                .clone(),
        };

        let asset_id = SignatureAssetId::new(self.next_id("signature")).expect("a counted id");
        let shown = shown_size(&picture, &image);
        self.signature_images.stored.push(Stored {
            account_id: account_id.clone(),
            id: asset_id.clone(),
            picture,
            shown,
        });

        Ok(SignatureImage {
            content_id: content_id(&asset_id),
            asset_id,
            height: shown.1,
            width: shown.0,
            ..image
        })
    }

    /// The image a message carries for its signature, if it shows one that is still stored.
    pub(super) fn signature_image_to_send(
        &self,
        account_id: &AccountId,
        signature: &SignatureSnapshot,
    ) -> Option<OutgoingFile> {
        let (asset_id, content_id) = signature.image()?;
        let stored = self.signature_images.find(account_id, asset_id).ok()?;

        Some(OutgoingFile {
            bytes: Arc::clone(&stored.picture.bytes),
            content_id: Some(content_id.clone()),
            filename: "signature".to_owned(),
            id: asset_id.as_str().to_owned(),
            media_type: stored.picture.media_type.clone(),
        })
    }
}

fn shown_size(picture: &Picture, image: &SignatureImage) -> (NonZeroU32, NonZeroU32) {
    signature_image_size(
        picture.width.get(),
        picture.height.get(),
        image.frame,
        image.size,
    )
}

fn content_id(asset_id: &SignatureAssetId) -> ContentId {
    ContentId::new(format!("{asset_id}@kisa")).expect("a counted id in an address")
}
