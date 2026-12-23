//! Per-account settings, signature images and the database import.

use std::num::NonZeroU32;
use std::sync::Arc;

use crate::ids::{AccountId, SignatureAssetId, SignatureStageId};
use crate::signature::EmailSignature;
use crate::validation::Validity;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountSettings {
    pub account_id: AccountId,
    /// Whether brand-new conversations may be categorized once in the background.
    pub categorization_enabled: bool,
    /// Inserted into new messages and, if it says so, replies.
    pub email_signature: EmailSignature,
    /// Whether newly synced unread Inbox messages may produce an OS notification.
    pub notifications_enabled: bool,
    /// Whether system labels are shown next to conversations.
    pub show_system_labels: bool,
}

impl AccountSettings {
    /// How an account without a stored row behaves.
    pub fn defaults(account_id: AccountId) -> Self {
        Self {
            account_id,
            categorization_enabled: false,
            email_signature: EmailSignature::default(),
            notifications_enabled: true,
            show_system_labels: true,
        }
    }
}

/// Where a saved signature's image comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignatureImageSource {
    Existing {
        asset_id: SignatureAssetId,
    },
    Staged {
        stage_id: SignatureStageId,
    },
    Copy {
        asset_id: SignatureAssetId,
        source_account_id: AccountId,
    },
}

/// Changes one setting of one account and leaves the others.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(
    clippy::large_enum_variant,
    reason = "few exist at once, so matching without a box matters more"
)]
pub enum AccountSettingsUpdate {
    Categorization {
        account_id: AccountId,
        enabled: bool,
    },
    Signature {
        account_id: AccountId,
        signature: EmailSignature,
        image: Option<SignatureImageSource>,
    },
    Notifications {
        account_id: AccountId,
        enabled: bool,
    },
    SystemLabels {
        account_id: AccountId,
        show: bool,
    },
}

impl AccountSettingsUpdate {
    pub fn account_id(&self) -> &AccountId {
        match self {
            Self::Categorization { account_id, .. }
            | Self::Signature { account_id, .. }
            | Self::Notifications { account_id, .. }
            | Self::SystemLabels { account_id, .. } => account_id,
        }
    }

    pub fn validate(&self) -> Validity {
        match self {
            Self::Signature { signature, .. } => signature.validate(),
            _ => Ok(()),
        }
    }
}

/// A signature image read and converted, waiting to be saved with the signature.
#[derive(Clone, PartialEq, Eq)]
pub struct StagedSignatureImage {
    pub media_type: String,
    pub natural_height: NonZeroU32,
    pub natural_width: NonZeroU32,
    pub preview_bytes: Arc<[u8]>,
    pub stage_id: SignatureStageId,
}

redacted_debug!(StagedSignatureImage {
    stage_id,
    media_type,
    natural_height,
    natural_width
});

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignatureVariant {
    /// As recipients receive it.
    Rendered,
    /// As the user uploaded it.
    Source,
}

#[derive(Clone, PartialEq, Eq)]
pub struct SignaturePreview {
    pub bytes: Arc<[u8]>,
    pub height: NonZeroU32,
    pub media_type: String,
    pub width: NonZeroU32,
}

redacted_debug!(SignaturePreview {
    media_type,
    height,
    width
});

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportFileKind {
    Database,
    RecoveryKey,
}

/// What restarting for an import does: a development build can only quit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestartKind {
    Quit,
    Relaunch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportState {
    Importing,
    None,
    RestartPending,
}

/// Whether an import is running or waiting for a restart. It carries no path or name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImportStatus {
    pub restart: RestartKind,
    pub state: ImportState,
}

/// The steps of an import, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportProgress {
    Copying,
    Validating,
    Preparing,
    Ready,
}
