//! Gmail, whose own extensions name messages, threads and labels.

use crate::dialects::MessageIdentity;
use crate::ids::{LabelId, MailboxRole, MessageId, SystemLabel, ThreadId, user_label_id};
use crate::session::{FetchFields, FetchedMessage, ImapMailbox};
use crate::store::UserLabel;

/// Said when a Gmail account lists no All Mail, the one mailbox its mail is read from. Gmail lets
/// a user leave a label out of what mail apps see ("Show in IMAP", under Labels in its settings),
/// and guides for other mail apps recommend it for All Mail. The words start from what Kisa sees
/// and name the setting as the remedy: that Gmail drops a hidden All Mail from its list is how the
/// setting is documented, and has not been tried here.
pub const ALL_MAIL_HIDDEN: &str = "Gmail is not showing All Mail to Kisa, and that is where this account's mail is read from. In Gmail's settings, open Labels and turn on \"Show in IMAP\" for All Mail.";

/// The most digits a 64-bit id has.
const MAX_ID_DIGITS: usize = 20;

pub(super) fn identify(message: &FetchedMessage) -> Option<MessageIdentity> {
    let message_id = decimal(message.gmail_message_id.as_deref())?;
    let thread_id = decimal(message.gmail_thread_id.as_deref())?;

    Some(MessageIdentity {
        message_id: MessageId::new(message_id).ok()?,
        thread_id: ThreadId::new(thread_id).ok()?,
    })
}

fn decimal(id: Option<&str>) -> Option<&str> {
    id.filter(|id| {
        (1..=MAX_ID_DIGITS).contains(&id.len()) && id.bytes().all(|byte| byte.is_ascii_digit())
    })
}

/// Gmail's labels for the copy, and the label of a mailbox outside All Mail.
pub(super) fn copy_labels(
    message: &FetchedMessage,
    mailbox: &ImapMailbox,
) -> impl Iterator<Item = LabelId> {
    let folder = match mailbox.role {
        MailboxRole::Junk => Some(SystemLabel::Spam.into()),
        MailboxRole::Trash => Some(SystemLabel::Trash.into()),
        _ => None,
    };

    message
        .gmail_labels
        .iter()
        .flatten()
        .filter_map(|label| label_id(label))
        .chain(folder)
}

fn label_id(label: &str) -> Option<LabelId> {
    let Some(system) = label.strip_prefix('\\') else {
        return (!label.is_empty()).then(|| user_label_id(label));
    };

    // Any other, such as `\Muted`, has no meaning in Kisa.
    [
        ("draft", SystemLabel::Draft),
        ("important", SystemLabel::Important),
        ("inbox", SystemLabel::Inbox),
        ("sent", SystemLabel::Sent),
        ("starred", SystemLabel::Starred),
    ]
    .into_iter()
    .find(|(name, _)| system.eq_ignore_ascii_case(name))
    .map(|(_, label)| label.into())
}

pub(super) fn skeleton_fields() -> FetchFields {
    FetchFields {
        envelope: true,
        flags: true,
        gmail: true,
        internal_date: true,
        size: true,
        ..FetchFields::default()
    }
}

pub(super) fn is_synced(role: MailboxRole) -> bool {
    matches!(
        role,
        MailboxRole::All | MailboxRole::Junk | MailboxRole::Trash
    )
}

pub(super) fn unreadable(mailboxes: &[ImapMailbox]) -> Option<&'static str> {
    let has_all_mail = mailboxes
        .iter()
        .any(|mailbox| mailbox.role == MailboxRole::All && mailbox.selectable);

    (!has_all_mail).then_some(ALL_MAIL_HIDDEN)
}

pub(super) fn user_labels(mailboxes: &[ImapMailbox]) -> Vec<UserLabel> {
    let container = system_container(mailboxes);
    let is_system = |mailbox: &ImapMailbox| {
        container.is_some_and(|container| {
            mailbox
                .path
                .strip_prefix(container)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(&mailbox.delimiter))
        })
    };

    mailboxes
        .iter()
        .filter(|mailbox| mailbox.role == MailboxRole::None && !is_system(mailbox))
        .map(|mailbox| UserLabel {
            id: user_label_id(&mailbox.path),
            name: mailbox.path.clone(),
            path: mailbox.path.clone(),
        })
        .collect()
}

/// Gmail keeps its special folders under one container whose name is localized (`[Gmail]`,
/// `[Google Mail]`). It is the parent of the All Mail folder, and nothing under it is a user
/// label.
fn system_container(mailboxes: &[ImapMailbox]) -> Option<&str> {
    let all_mail = mailboxes
        .iter()
        .find(|mailbox| mailbox.role == MailboxRole::All)?;
    let separator = all_mail.path.rfind(&all_mail.delimiter)?;

    (separator > 0).then(|| &all_mail.path[..separator])
}
