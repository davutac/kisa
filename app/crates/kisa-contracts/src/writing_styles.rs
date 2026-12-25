//! The styles AI writes in, and learning them from the mail the user sent.

use crate::ai::AiModelSelection;
use crate::ids::{AccountId, WritingStyleId};
use crate::validation::{Validity, at_most, not_empty, require};

pub const MAX_WRITING_STYLES: usize = 20;
pub const MAX_STYLE_NAME_LENGTH: usize = 40;
pub const MAX_STYLE_INSTRUCTIONS_LENGTH: usize = 2_000;
pub const MAX_STYLE_DESCRIPTION_LENGTH: usize = 300;
pub const MAX_STYLE_EXAMPLES: usize = 5;
/// The most sent emails a model reads to learn a style.
pub const MAX_STYLE_EMAILS: usize = 60;

/// How a text that a model writes should sound. All accounts share the styles.
#[derive(Clone, PartialEq, Eq)]
pub struct WritingStyle {
    pub id: WritingStyleId,
    pub name: String,
    pub instructions: String,
    pub examples: Vec<StyleExample>,
    /// It is as Kisa came with it, so it may be rewritten from the user's sent mail.
    pub is_generic: bool,
}

redacted_debug!(WritingStyle { id, is_generic });

/// Something the user sent that shows a style. It is mail, and goes with its account.
#[derive(Clone, PartialEq, Eq)]
pub struct StyleExample {
    pub id: StyleExampleId,
    pub account_id: AccountId,
    pub text: String,
}

redacted_debug!(StyleExample { id, account_id });

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StyleExampleId(pub i64);

/// A style as the user wrote or changed it.
#[derive(Clone, PartialEq, Eq)]
pub struct WritingStyleInput {
    pub id: WritingStyleId,
    pub name: String,
    pub instructions: String,
    /// Those of its examples that stay. Others are deleted; none can be added.
    pub kept_examples: Vec<StyleExampleId>,
}

redacted_debug!(WritingStyleInput { id, kept_examples });

impl WritingStyleInput {
    pub fn validate(&self) -> Validity {
        not_empty(self.name.trim())?;
        at_most(self.name.trim(), MAX_STYLE_NAME_LENGTH)?;
        not_empty(self.instructions.trim())?;
        at_most(self.instructions.trim(), MAX_STYLE_INSTRUCTIONS_LENGTH)
    }
}

/// Tells one learning from the next: each has a higher number than the one before, for as long as Kisa
/// runs. Who asks makes it up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StyleLessonId(pub u64);

/// What to learn from the mail that these accounts sent. Asking for it is the user's consent to a
/// model reading that mail, so the interface says so first.
#[derive(Clone, PartialEq, Eq)]
pub struct LearnStylesRequest {
    pub id: StyleLessonId,
    pub account_ids: Vec<AccountId>,
    pub lesson: StyleLesson,
    /// `None` uses the settings' choice.
    pub model: Option<AiModelSelection>,
}

redacted_debug!(LearnStylesRequest {
    id,
    account_ids,
    lesson,
    model
});

#[derive(Clone, PartialEq, Eq)]
pub enum StyleLesson {
    /// Rewrites the styles that are still generic. One that too few emails fit stays as it is.
    Generic,
    /// Adds the style that the user describes, such as "how I write to clients".
    Described(String),
}

impl std::fmt::Debug for StyleLesson {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Generic => "Generic",
            Self::Described(_) => "Described(..)",
        })
    }
}

impl LearnStylesRequest {
    pub fn validate(&self) -> Validity {
        require(!self.account_ids.is_empty())?;
        if let StyleLesson::Described(description) = &self.lesson {
            not_empty(description.trim())?;
            at_most(description, MAX_STYLE_DESCRIPTION_LENGTH)?;
        }
        self.model
            .as_ref()
            .map_or(Ok(()), AiModelSelection::validate)
    }
}

/// How many cached emails an account sent, counted no further than [`MAX_STYLE_EMAILS`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SentMailCount {
    pub account_id: AccountId,
    pub count: usize,
}
