//! Email signatures as stored and edited. Compiling one to HTML and cleaning up what the user
//! typed (URLs, blank rows) belong to `kisa-shared`.

use std::num::NonZeroU32;

use serde::{Deserialize, Serialize};

use crate::ids::{AccountId, ContentId, SignatureAssetId};
use crate::validation::{Validity, at_most, at_most_if_given, is_hex_color, not_empty, require};

pub const MAX_SIGNATURE_TEXT_LENGTH: usize = 10_000;
pub const MAX_SIGNATURE_HTML_LENGTH: usize = 100_000;
pub const MAX_SIGNATURE_NAME_LENGTH: usize = 120;
pub const MAX_SIGNATURE_ROLE_LENGTH: usize = 120;
pub const MAX_SIGNATURE_COMPANY_LENGTH: usize = 120;
pub const MAX_SIGNATURE_NOTE_LENGTH: usize = 280;
pub const MAX_SIGNATURE_ALT_LENGTH: usize = 120;
pub const MAX_SIGNATURE_URL_LENGTH: usize = 500;
pub const MAX_SIGNATURE_ITEM_LABEL_LENGTH: usize = 80;
pub const MAX_SIGNATURE_ITEM_VALUE_LENGTH: usize = 500;
pub const MAX_SIGNATURE_ITEMS: usize = 8;

named_enum! {
    pub enum SignatureLayout {
        Split = "split",
        Stacked = "stacked",
        /// Shows no image.
        Minimal = "minimal",
    }
}

named_enum! {
    pub enum SignatureImageFrame {
        Circle = "circle",
        Rounded = "rounded",
        Logo = "logo",
    }
}

named_enum! {
    pub enum SignatureImageSize {
        Sm = "sm",
        Md = "md",
        Lg = "lg",
    }
}

named_enum! {
    pub enum SignatureItemKind {
        Link = "link",
        Email = "email",
        Phone = "phone",
        Text = "text",
    }
}

serde_by_name!(
    SignatureLayout,
    SignatureImageFrame,
    SignatureImageSize,
    SignatureItemKind
);

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignatureImage {
    pub alt: String,
    pub asset_id: SignatureAssetId,
    pub content_id: ContentId,
    pub frame: SignatureImageFrame,
    pub height: NonZeroU32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub href: Option<String>,
    pub size: SignatureImageSize,
    pub width: NonZeroU32,
}

redacted_debug!(SignatureImage {
    asset_id,
    content_id,
    frame,
    height,
    size,
    width
});

impl SignatureImage {
    pub fn validate(&self) -> Validity {
        at_most(&self.alt, MAX_SIGNATURE_ALT_LENGTH)?;
        at_most_if_given(self.href.as_deref(), MAX_SIGNATURE_URL_LENGTH)
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignatureItem {
    pub id: String,
    pub kind: SignatureItemKind,
    pub label: String,
    pub value: String,
}

redacted_debug!(SignatureItem { id, kind });

impl SignatureItem {
    pub fn validate(&self) -> Validity {
        not_empty(&self.id)?;
        at_most(&self.label, MAX_SIGNATURE_ITEM_LABEL_LENGTH)?;
        at_most(&self.value, MAX_SIGNATURE_ITEM_VALUE_LENGTH)
    }
}

/// A signature built from fields.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StructuredSignature {
    /// `#rrggbb` in either case.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent_color: Option<String>,
    pub company: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub company_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<SignatureImage>,
    pub include_on_replies: bool,
    pub items: Vec<SignatureItem>,
    pub layout: SignatureLayout,
    pub name: String,
    pub note: String,
    pub role: String,
}

redacted_debug!(StructuredSignature {
    image,
    include_on_replies,
    items,
    layout
});

impl Default for StructuredSignature {
    fn default() -> Self {
        Self {
            accent_color: None,
            company: String::new(),
            company_url: None,
            image: None,
            include_on_replies: true,
            items: Vec::new(),
            layout: SignatureLayout::Split,
            name: String::new(),
            note: String::new(),
            role: String::new(),
        }
    }
}

impl StructuredSignature {
    pub fn validate(&self) -> Validity {
        require(
            self.accent_color
                .as_deref()
                .is_none_or(|color| is_hex_color(color, true)),
        )?;
        at_most(&self.company, MAX_SIGNATURE_COMPANY_LENGTH)?;
        at_most_if_given(self.company_url.as_deref(), MAX_SIGNATURE_URL_LENGTH)?;
        self.image
            .as_ref()
            .map_or(Ok(()), SignatureImage::validate)?;
        require(self.items.len() <= MAX_SIGNATURE_ITEMS)?;
        self.items.iter().try_for_each(SignatureItem::validate)?;
        at_most(&self.name, MAX_SIGNATURE_NAME_LENGTH)?;
        at_most(&self.note, MAX_SIGNATURE_NOTE_LENGTH)?;
        at_most(&self.role, MAX_SIGNATURE_ROLE_LENGTH)
    }
}

/// A signature written as rich text.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FreeformSignature {
    pub html: String,
    pub include_on_replies: bool,
    pub text: String,
}

redacted_debug!(FreeformSignature { include_on_replies });

impl FreeformSignature {
    pub fn validate(&self) -> Validity {
        at_most(&self.html, MAX_SIGNATURE_HTML_LENGTH)?;
        at_most(&self.text, MAX_SIGNATURE_TEXT_LENGTH)
    }
}

/// An account's signature. The default is the empty structured one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "lowercase")]
#[allow(
    clippy::large_enum_variant,
    reason = "few exist at once, so matching without a box matters more"
)]
pub enum EmailSignature {
    Structured(StructuredSignature),
    Freeform(FreeformSignature),
}

impl Default for EmailSignature {
    fn default() -> Self {
        Self::Structured(StructuredSignature::default())
    }
}

impl EmailSignature {
    pub fn validate(&self) -> Validity {
        match self {
            Self::Structured(signature) => signature.validate(),
            Self::Freeform(signature) => signature.validate(),
        }
    }

    /// Reads the JSON of an `account_settings` row. Rows from before structured signatures hold
    /// only `html` and `text` and read as freeform; anything unreadable reads as empty.
    ///
    /// The result is as stored. Pass it through `kisa-shared`'s normalization before use, which
    /// also turns a blank signature into the empty one.
    pub fn from_stored_json(json: &str) -> Self {
        #[derive(Deserialize)]
        struct Legacy {
            html: String,
            text: String,
        }

        if let Ok(signature) = serde_json::from_str::<Self>(json)
            && signature.validate().is_ok()
        {
            return signature;
        }

        serde_json::from_str::<Legacy>(json).map_or_else(
            |_| Self::default(),
            |Legacy { html, text }| {
                Self::Freeform(FreeformSignature {
                    html,
                    include_on_replies: true,
                    text,
                })
            },
        )
    }

    pub fn image_asset_id(&self) -> Option<&SignatureAssetId> {
        match self {
            Self::Structured(signature) => signature.image.as_ref().map(|image| &image.asset_id),
            Self::Freeform(_) => None,
        }
    }
}

/// A signature as compiled for one draft, stored with it, so a later change to the account's
/// signature does not alter a message already written.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignatureSnapshot {
    pub account_id: AccountId,
    pub html: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_asset_id: Option<SignatureAssetId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_content_id: Option<ContentId>,
    pub text: String,
}

redacted_debug!(SignatureSnapshot {
    account_id,
    image_asset_id,
    image_content_id
});

impl SignatureSnapshot {
    pub fn validate(&self) -> Validity {
        at_most(&self.html, MAX_SIGNATURE_HTML_LENGTH)?;
        at_most(&self.text, MAX_SIGNATURE_TEXT_LENGTH)
    }

    /// The image to send with it, which needs both its asset and the id the HTML refers to.
    pub fn image(&self) -> Option<(&SignatureAssetId, &ContentId)> {
        self.image_asset_id
            .as_ref()
            .zip(self.image_content_id.as_ref())
    }
}
