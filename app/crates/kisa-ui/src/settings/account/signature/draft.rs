//! What the editor of a signature holds, and the signature it comes to.

use kisa_composer::ComposerDoc;
use kisa_contracts::{
    AccountId, ContentId, EmailSignature, FreeformSignature, SignatureAssetId, SignatureImage,
    SignatureImageFrame, SignatureImageSize, SignatureImageSource, SignatureItem,
    SignatureItemKind, SignatureLayout, StructuredSignature,
};
use kisa_shared::signature::{normalize_signature, normalize_signature_url, signature_image_size};
use rune::{Image, TextEdit};

/// Stands in for the id a saved image gets. The preview has the image itself.
const PREVIEW_CONTENT_ID: &str = "preview@signature.kisa.email";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Mode {
    #[default]
    Card,
    Freeform,
}

/// Both forms at once: what was entered in one is there when the user comes back to it.
pub(super) struct Draft {
    pub mode: Mode,
    pub include_on_replies: bool,
    pub layout: SignatureLayout,
    pub accent: Option<String>,
    pub name: TextEdit,
    pub role: TextEdit,
    pub company: TextEdit,
    pub company_url: TextEdit,
    pub note: TextEdit,
    pub picture: Option<Picture>,
    pub items: Vec<Item>,
    pub doc: ComposerDoc,
    /// What `doc` gave out at its last change. Until then it is what was stored, so that opening
    /// the editor changes nothing.
    pub html: String,
    pub text: String,
}

pub(super) struct Picture {
    /// Follows the name until it differs from it.
    pub alt: String,
    pub frame: SignatureImageFrame,
    pub size: SignatureImageSize,
    pub href: TextEdit,
    /// Width and height.
    pub natural: (u32, u32),
    pub shown: Option<Shown>,
    pub source: SignatureImageSource,
}

/// The image itself, once it is here.
#[derive(Clone)]
pub(super) struct Shown {
    pub image: Image,
    pub data_url: String,
}

pub(super) struct Item {
    pub id: String,
    pub kind: SignatureItemKind,
    pub label: TextEdit,
    pub value: TextEdit,
}

impl Item {
    pub fn is_invalid(&self) -> bool {
        self.kind == SignatureItemKind::Link && is_bad_link(&self.value.text)
    }
}

/// An address that is there but leads nowhere.
pub(super) fn is_bad_link(typed: &str) -> bool {
    !typed.trim().is_empty() && normalize_signature_url(typed).is_none()
}

impl Default for Draft {
    fn default() -> Self {
        Self::of(&EmailSignature::default(), None)
    }
}

impl Draft {
    /// `copied_from` is the other account whose image the signature still names.
    pub fn of(signature: &EmailSignature, copied_from: Option<&AccountId>) -> Self {
        match signature {
            EmailSignature::Structured(signature) => Self::of_card(signature, copied_from),
            EmailSignature::Freeform(signature) => Self {
                mode: Mode::Freeform,
                include_on_replies: signature.include_on_replies,
                doc: ComposerDoc::new(&signature.html),
                html: signature.html.clone(),
                text: signature.text.clone(),
                ..Self::of_card(&StructuredSignature::default(), None)
            },
        }
    }

    fn of_card(signature: &StructuredSignature, copied_from: Option<&AccountId>) -> Self {
        let picture = signature.image.as_ref().map(|image| Picture {
            alt: image.alt.clone(),
            frame: image.frame,
            size: image.size,
            href: TextEdit::new(image.href.clone().unwrap_or_default()),
            natural: (image.width.get(), image.height.get()),
            shown: None,
            source: match copied_from {
                Some(account_id) => SignatureImageSource::Copy {
                    asset_id: image.asset_id.clone(),
                    source_account_id: account_id.clone(),
                },
                None => SignatureImageSource::Existing {
                    asset_id: image.asset_id.clone(),
                },
            },
        });
        let item = |item: &SignatureItem| Item {
            id: item.id.clone(),
            kind: item.kind,
            label: TextEdit::new(item.label.clone()),
            value: TextEdit::new(item.value.clone()),
        };
        Self {
            mode: Mode::Card,
            include_on_replies: signature.include_on_replies,
            layout: signature.layout,
            accent: signature.accent_color.clone(),
            name: TextEdit::new(signature.name.clone()),
            role: TextEdit::new(signature.role.clone()),
            company: TextEdit::new(signature.company.clone()),
            company_url: TextEdit::new(signature.company_url.clone().unwrap_or_default()),
            note: TextEdit::new(signature.note.clone()),
            picture,
            items: signature.items.iter().map(item).collect(),
            doc: ComposerDoc::new(""),
            html: String::new(),
            text: String::new(),
        }
    }

    /// The signature of the form on screen, with where its image comes from.
    pub fn signature(&self) -> (EmailSignature, Option<SignatureImageSource>) {
        if self.mode == Mode::Freeform {
            let signature = EmailSignature::Freeform(FreeformSignature {
                html: self.html.clone(),
                include_on_replies: self.include_on_replies,
                text: self.text.clone(),
            });
            return (normalize_signature(signature), None);
        }
        let signature = normalize_signature(EmailSignature::Structured(StructuredSignature {
            accent_color: self.accent.clone(),
            company: self.company.text.clone(),
            company_url: trimmed(&self.company_url),
            image: self.picture.as_ref().and_then(Picture::image),
            include_on_replies: self.include_on_replies,
            items: self
                .items
                .iter()
                .map(|item| SignatureItem {
                    id: item.id.clone(),
                    kind: item.kind,
                    label: item.label.text.clone(),
                    value: item.value.text.clone(),
                })
                .collect(),
            layout: self.layout,
            name: self.name.text.clone(),
            note: self.note.text.clone(),
            role: self.role.text.clone(),
        }));
        let has_image =
            matches!(&signature, EmailSignature::Structured(card) if card.image.is_some());
        let source = self.picture.as_ref().filter(|_| has_image);
        (signature, source.map(|picture| picture.source.clone()))
    }

    /// Whether saving would change nothing.
    pub fn is_same(&self, stored: &EmailSignature) -> bool {
        let is_new = self.picture.as_ref().is_some_and(|picture| {
            !matches!(picture.source, SignatureImageSource::Existing { .. })
        });
        !is_new && comparable(self.signature().0) == comparable(normalize_signature(stored.clone()))
    }

    pub fn has_bad_link(&self) -> bool {
        let picture = self
            .picture
            .as_ref()
            .filter(|_| self.layout != SignatureLayout::Minimal);
        self.mode == Mode::Card
            && (is_bad_link(&self.company_url.text)
                || picture.is_some_and(|picture| is_bad_link(&picture.href.text))
                || self.items.iter().any(Item::is_invalid))
    }
}

fn trimmed(edit: &TextEdit) -> Option<String> {
    let text = edit.text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// Without what the engine works out for an image when it saves it.
fn comparable(mut signature: EmailSignature) -> EmailSignature {
    if let EmailSignature::Structured(card) = &mut signature
        && let Some(image) = &mut card.image
        && let Some(content_id) = preview_id()
    {
        image.content_id = content_id;
        (image.width, image.height) = signature_image_size(1, 1, image.frame, image.size);
    }
    signature
}

fn preview_id() -> Option<ContentId> {
    ContentId::new(PREVIEW_CONTENT_ID).ok()
}

impl Picture {
    fn image(&self) -> Option<SignatureImage> {
        let (width, height) = self.natural;
        let (width, height) = signature_image_size(width, height, self.frame, self.size);
        let asset_id = match &self.source {
            SignatureImageSource::Existing { asset_id }
            | SignatureImageSource::Copy { asset_id, .. } => asset_id.clone(),
            // It gets its real one when it is saved.
            SignatureImageSource::Staged { stage_id } => {
                SignatureAssetId::new(stage_id.as_str()).ok()?
            }
        };
        Some(SignatureImage {
            alt: self.alt.clone(),
            asset_id,
            content_id: preview_id()?,
            frame: self.frame,
            height,
            href: trimmed(&self.href),
            size: self.size,
            width,
        })
    }
}
