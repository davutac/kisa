use kisa_contracts::ThreadMessage;

/// Whether "Always display images from this sender" may apply to a message. It names an address,
/// and a From address is whatever the sender wrote, so it applies only where Gmail authenticated
/// the sender, and never in Spam, where the server has already judged the message suspicious. The
/// engine asks the same before it looks up a sender's logo.
pub fn can_apply_sender_trust(message: &ThreadMessage) -> bool {
    is_trustworthy_sender(
        message.sender_authenticated,
        message.label_ids.iter().map(AsRef::as_ref),
    )
}

/// [`can_apply_sender_trust`] for a message that is not in the form the UI gets.
pub fn is_trustworthy_sender<'a>(
    sender_authenticated: bool,
    label_ids: impl IntoIterator<Item = &'a str>,
) -> bool {
    sender_authenticated && !label_ids.into_iter().any(|label| label == "SPAM")
}
