//! App settings, UI preferences, window state, account and AI settings, templates, writing styles, signature
//! images.
//!
//! The first three are small files in the profile folder, written behind the caller by one
//! [`FileWriter`]. The rest are rows of the mail database.
//!
//! What fails answers with words for the user; the reason goes to the log without content.

mod account_settings;
mod ai_settings;
mod app_settings;
mod file_writer;
mod signature_images;
mod templates;
mod ui_preferences;
mod window_state;
mod writing_styles;

pub use account_settings::AccountSettingsService;
pub use ai_settings::{load_ai_settings, save_ai_settings};
pub use app_settings::AppSettingsFile;
pub use file_writer::FileWriter;
pub use templates::TemplateService;
pub use ui_preferences::UiPreferencesFile;
pub use window_state::{Bounds, WindowKind, WindowState, WindowStates};
pub use writing_styles::{LearnedStyle, StyleTarget, WritingStyleService, load_writing_styles};

use kisa_contracts::UserError;
use kisa_db::StoreError;

/// A failed job in the words it was given.
fn store_failure(error: StoreError) -> UserError {
    tracing::warn!(what = error.what, reason = %error.reason, "a settings query failed");
    error.what.into()
}
