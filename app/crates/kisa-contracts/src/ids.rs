//! Identifiers. Each is its own type so an id of one kind cannot be passed for another.

use std::borrow::Borrow;
use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::validation::InvalidRequest;

/// Milliseconds since the Unix epoch.
pub type EpochMs = i64;

/// The window a request comes from. It owns attachment authorizations, staged signature images,
/// held sends and scheduled edits, which are released when it closes
/// ([`KisaService::window_closed`](crate::KisaService::window_closed)).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WindowId(pub u64);

/// A non-empty text id, or one with the given extra rule. Cloning is a reference count, since
/// ids are copied into every row, key and event.
macro_rules! text_id {
    ($(#[$meta:meta])* $name:ident $(, where $rule:expr)?) => {
        $(#[$meta])*
        #[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(Arc<str>);

        impl $name {
            /// Fails for an empty or malformed value.
            pub fn new(value: impl Into<Arc<str>>) -> Result<Self, InvalidRequest> {
                let value = value.into();
                let valid = !value.is_empty() $(&& $rule(&value))?;
                if valid { Ok(Self(value)) } else { Err(InvalidRequest) }
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str {
                &self.0
            }
        }

        impl Borrow<str> for $name {
            fn borrow(&self) -> &str {
                &self.0
            }
        }

        impl PartialEq<str> for $name {
            fn eq(&self, other: &str) -> bool {
                &*self.0 == other
            }
        }

        impl PartialEq<&str> for $name {
            fn eq(&self, other: &&str) -> bool {
                &*self.0 == *other
            }
        }

        impl From<$name> for String {
            fn from(id: $name) -> Self {
                id.0.as_ref().to_owned()
            }
        }

        impl TryFrom<String> for $name {
            type Error = InvalidRequest;

            fn try_from(value: String) -> Result<Self, InvalidRequest> {
                Self::new(value)
            }
        }

        impl TryFrom<&str> for $name {
            type Error = InvalidRequest;

            fn try_from(value: &str) -> Result<Self, InvalidRequest> {
                Self::new(value)
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(&self.0)
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                Self::new(String::deserialize(deserializer)?).map_err(serde::de::Error::custom)
            }
        }
    };
}

macro_rules! shown_id {
    ($($name:ident),+ $(,)?) => {$(
        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Debug::fmt(&*self.0, f)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    )+};
}

text_id!(
    /// A connected account: its address in lower case, as stored. It is also the address shown.
    AccountId
);
text_id!(
    /// A conversation. Unique only within its account.
    ThreadId
);
text_id!(
    /// A message. Unique only within its account.
    MessageId
);
text_id!(
    /// A label: a system label such as `INBOX`, or `u:` and the label's path. Unique only within
    /// its account.
    LabelId
);
text_id!(DraftId);
text_id!(TemplateId);
text_id!(
    /// A style that AI writes in.
    WritingStyleId
);
text_id!(
    /// An attachment of a received message: its IMAP section.
    AttachmentId
);
text_id!(
    /// Names an outgoing attachment within the window it was authorized for.
    ReferenceId
);
text_id!(
    /// A stored signature image.
    SignatureAssetId
);
text_id!(
    /// A signature image chosen but not saved yet, held for one window.
    SignatureStageId
);
text_id!(
    /// One run of the database import, from choosing its files to restarting.
    ImportSessionId
);
text_id!(
    /// The right to send one authorized file, once, from one window. Whoever holds it can attach
    /// the file, so it is never printed.
    AttachmentCapability
);
text_id!(
    /// The `local@domain` an inline image is referred to by, without the `cid:`.
    ContentId,
    where is_content_id
);

shown_id!(
    WritingStyleId,
    AccountId,
    ThreadId,
    MessageId,
    LabelId,
    DraftId,
    TemplateId,
    AttachmentId,
    ReferenceId,
    SignatureAssetId,
    SignatureStageId,
    ImportSessionId,
    ContentId,
);

impl fmt::Debug for AttachmentCapability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AttachmentCapability(..)")
    }
}

/// `^[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+$`
fn is_content_id(value: &str) -> bool {
    value.split_once('@').is_some_and(|(local, domain)| {
        !local.is_empty()
            && !domain.is_empty()
            && local
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._%+-".contains(&byte))
            && domain
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b".-".contains(&byte))
    })
}
