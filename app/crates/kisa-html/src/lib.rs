//! Everything between a stored message body and the document shown in the
//! isolated web view. A message's HTML is hostile input: what this crate
//! hands on runs nothing, reaches no network until the reader allows its
//! images, and is read in time linear in its length.
//!
//! No I/O, no web view and no threads. `kisa-webview` shows the documents made
//! here and runs the scripts that come with them.

mod active_elements;
mod address;
mod external_link;
mod inline_images;
mod js_text;
mod message_document;
mod quoted_html;
mod quoted_messages;
mod quoted_text;
mod remote_images;
mod surface;
mod text_message;

use regex::Regex;

pub use active_elements::neutralize_active_elements;
pub use external_link::external_link;
pub use inline_images::{
    InlineImageCandidate, MAX_INLINE_IMAGE_BYTES, MAX_INLINE_MESSAGE_BYTES,
    collect_referenced_content_ids, fill_inline_images, is_inline_image_media_type,
    normalize_content_id, select_inline_images, to_image_data_url,
};
pub use message_document::{
    ADAPT_COLORS, EmailDocumentOptions, FILL_INLINE_IMAGES, MessageDocument, PREPARE_LINKS,
    PageScript, create_email_document, inline_images_argument, resolve_copy_text,
};
pub use quoted_html::{QuotedHtmlMessage, SplitQuotedHtml, rendered_text, split_quoted_html};
pub use quoted_messages::{
    BodyContent, QuotedMessage, SplitMessageBody, match_quoted_messages, quotes_someone,
    split_quoted_messages,
};
pub use quoted_text::headers::is_forward_subject;
pub use quoted_text::sender::{QuoteSender, parse_quote_sender};
pub use quoted_text::{
    QuotedText, QuotedTextChain, find_quoted_text_start, split_quoted_text_chain,
};
pub use remote_images::{RemoteImageScan, block_remote_images, contains_remote_images};
pub use surface::{
    ColorScheme, MessageColors, Surface, SurfacePlan, has_dark_scheme_rule, has_own_colors,
};
pub use text_message::{TEXT_MESSAGE_LAYOUT, TextMessageLayout};

/// Compiles a pattern written in this crate. None is built from a message, so
/// one that does not compile is a mistake the first test to use it shows.
fn pattern(source: &str) -> Regex {
    match Regex::new(source) {
        Ok(regex) => regex,
        Err(error) => panic!("invalid pattern in kisa-html: {error}"),
    }
}
