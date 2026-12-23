//! The document of the message editor: Kisa's HTML in, Rune's `TextEdit` to edit it, and the same
//! HTML and plain text Tiptap would give out again.
//!
//! What this gives is what gets sent, so its contract is Tiptap 3.35.2's behaviour, held in the
//! fixtures of `tests/`. The known differences are listed there, each with its reason.

mod commands;
mod doc;
mod flat;
mod flatten;
mod html;
mod keys;
mod link;
mod linkify;
mod lists;
mod paste;
mod plain_text;
mod slash;
mod subject;
mod template;
mod tree;
mod typing;
mod view;

pub use commands::{Command, ToolbarState};
pub use doc::{ComposerDoc, ComposerValue};
pub use keys::command_for;
pub use link::{LinkError, is_allowed_href, normalize_href};
pub use slash::SlashQuery;
pub use subject::{MAX_SUBJECT_LENGTH, SubjectDoc};
pub use template::fill_template;
pub use view::{EditorColors, EditorOptions, FindImage, TEXT, composer_editor, subject_editor};
