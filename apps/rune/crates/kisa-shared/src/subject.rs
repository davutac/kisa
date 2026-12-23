use std::borrow::Cow;

use kisa_contracts::MAX_SUBJECT_LENGTH;
use kisa_text::utf16;

/// A subject cut to the longest a message may have.
pub fn truncate_subject(subject: Cow<'_, str>) -> Cow<'_, str> {
    if utf16::is_longer_than(&subject, MAX_SUBJECT_LENGTH) {
        Cow::Owned(utf16::prefix(&subject, MAX_SUBJECT_LENGTH).to_owned())
    } else {
        subject
    }
}
