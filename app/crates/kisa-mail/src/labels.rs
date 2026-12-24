//! Creating, renaming and deleting labels.

use kisa_text::{utf16, whitespace};

use crate::errors::MailError;
use crate::ids::{LabelId, MailboxRole, user_label_id};
use crate::mutations::refresh_mailboxes;
use crate::session::MailboxSearch;
use crate::store::{DialectKind, LabelAt, LabelRename, MailboxRecord, ThreadChanges, UserLabel};
use crate::sync::{
    SyncScope, discover_mailboxes, merge_thread_changes, start_relabel, to_imap_mailbox,
};

/// Names that would read as, or collide with, a system mailbox.
const RESERVED_NAMES: [&str; 13] = [
    "[gmail]",
    "[google mail]",
    "all mail",
    "chats",
    "draft",
    "drafts",
    "important",
    "inbox",
    "sent",
    "spam",
    "starred",
    "trash",
    "unread",
];

/// In UTF-16 units.
const MAX_NAME_LENGTH: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabelPath {
    pub name: String,
    pub path: String,
}

/// A label name as the user typed it, with `/` nesting, turned into its mailbox path. `None` when
/// the server could not hold it as typed.
pub fn to_label_path(name: &str, delimiter: &str) -> Option<LabelPath> {
    let segments: Vec<&str> = name.split('/').map(whitespace::trim).collect();
    let separator = separator_of(delimiter);
    let is_reserved = segments
        .first()
        .is_some_and(|first| RESERVED_NAMES.contains(&first.to_lowercase().as_str()));

    if utf16::is_longer_than(name, MAX_NAME_LENGTH)
        || name.contains(|character: char| character.is_ascii_control())
        || segments.iter().any(|segment| segment.is_empty())
        || is_reserved
        || (separator != "/" && segments.iter().any(|segment| segment.contains(separator)))
    {
        return None;
    }

    Some(LabelPath {
        name: segments.join("/"),
        path: segments.join(separator),
    })
}

fn separator_of(delimiter: &str) -> &str {
    if delimiter.is_empty() { "/" } else { delimiter }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabelResult {
    pub id: LabelId,
    pub name: String,
}

/// A label created or renamed, and what that changed in the cache.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabelChange {
    pub changes: ThreadChanges,
    pub label: LabelResult,
}

/// The hierarchy separator new mailboxes get, as the server reports it.
fn delimiter_of(mailboxes: &[MailboxRecord]) -> &str {
    mailboxes
        .iter()
        .find(|mailbox| mailbox.path.eq_ignore_ascii_case("INBOX"))
        .or(mailboxes.first())
        .map_or("/", |mailbox| &mailbox.delimiter)
}

fn is_path_taken(mailboxes: &[MailboxRecord], path: &str, except: Option<&str>) -> bool {
    let path = path.to_lowercase();

    mailboxes
        .iter()
        .any(|mailbox| Some(mailbox.path.as_str()) != except && mailbox.path.to_lowercase() == path)
}

struct FoundLabel {
    delimiter: String,
    label: UserLabel,
    mailboxes: Vec<MailboxRecord>,
}

/// The user label behind `label_id`, resolved from the cached mailbox list.
async fn find_label(
    scope: &mut SyncScope<'_>,
    label_id: &LabelId,
) -> Result<FoundLabel, MailError> {
    let mailboxes = scope.store.get_mailboxes(&scope.account_id).await?;
    let listed: Vec<_> = mailboxes.iter().map(to_imap_mailbox).collect();
    let found = scope
        .dialect
        .user_labels(&listed)
        .into_iter()
        .find(|label| label.id == *label_id)
        .and_then(|label| {
            let mailbox = listed
                .into_iter()
                .find(|mailbox| mailbox.path == label.path)?;

            Some((label, mailbox.delimiter))
        });

    match found {
        Some((label, delimiter)) => Ok(FoundLabel {
            delimiter,
            label,
            mailboxes,
        }),
        None => Err(scope.refusal("This label no longer exists")),
    }
}

pub async fn create_label(scope: &mut SyncScope<'_>, name: &str) -> Result<LabelChange, MailError> {
    let mailboxes = scope.store.get_mailboxes(&scope.account_id).await?;

    let Some(target) = to_label_path(name, delimiter_of(&mailboxes)) else {
        return Err(scope.refusal("That label name can't be used"));
    };

    if is_path_taken(&mailboxes, &target.path, None) {
        return Err(scope.refusal("A label with this name already exists"));
    }

    scope.session.create_mailbox(&target.path).await?;
    let mut changes = discover_mailboxes(scope).await?.changes;

    // A folder is read from its first message on, so mail filed into it right away is picked up by
    // the next refresh rather than the walk.
    if scope.dialect != DialectKind::Gmail {
        let started = refresh_mailboxes(scope, &[&target.path]).await?;
        changes = merge_thread_changes([changes, started]);
    }

    Ok(LabelChange {
        changes,
        label: LabelResult {
            id: user_label_id(&target.name),
            name: target.name,
        },
    })
}

/// Renames on the server, then moves what is cached to the new name, so the label keeps its colour
/// and its mail is not walked again. That move is by rule, so the server is read to confirm it. A
/// folder is read where it is now: a server that renumbered it has it walked again. Gmail gives the
/// new label to the mail under the old one without reporting a change to that mail, so the labels
/// of cached copies are read again in the background.
pub async fn rename_label(
    scope: &mut SyncScope<'_>,
    label_id: &LabelId,
    name: &str,
) -> Result<LabelChange, MailError> {
    let FoundLabel {
        delimiter,
        label,
        mut mailboxes,
    } = find_label(scope, label_id).await?;

    let Some(target) = to_label_path(name, &delimiter) else {
        return Err(scope.refusal("That label name can't be used"));
    };

    if target.path == label.path {
        return Ok(LabelChange {
            changes: ThreadChanges::default(),
            label: LabelResult {
                id: label.id,
                name: label.name,
            },
        });
    }

    if is_path_taken(&mailboxes, &target.path, Some(&label.path)) {
        return Err(scope.refusal("A label with this name already exists"));
    }

    let id = user_label_id(&target.name);
    let is_gmail = scope.dialect == DialectKind::Gmail;
    scope
        .session
        .rename_mailbox(&label.path, &target.path)
        .await?;

    if is_gmail {
        // Asked for before the cache is moved, so a rename cut short after this still has its
        // labels read.
        mailboxes.retain(|mailbox| mailbox.synced);
        start_relabel(scope.store, &scope.account_id, &mailboxes).await?;
    }

    let under = format!("{}{}", target.path, separator_of(&delimiter));

    // Moved before discovery, which would otherwise drop the old mailbox's copies and its colour
    // and walk the new one from scratch.
    let renamed = scope
        .store
        .rename_label(
            &scope.account_id,
            LabelRename {
                delimiter,
                from: LabelAt {
                    id: label.id,
                    path: label.path,
                },
                to: LabelAt {
                    id: id.clone(),
                    path: target.path.clone(),
                },
            },
        )
        .await?;
    let discovery = discover_mailboxes(scope).await?;
    let mut results = vec![renamed, discovery.changes];

    if !is_gmail {
        let moved: Vec<&str> = discovery
            .mailboxes
            .iter()
            .map(|mailbox| mailbox.path.as_str())
            .filter(|path| *path == target.path || path.starts_with(&under))
            .collect();
        results.push(refresh_mailboxes(scope, &moved).await?);
    }

    Ok(LabelChange {
        changes: merge_thread_changes(results),
        label: LabelResult {
            id,
            name: target.name,
        },
    })
}

/// Deleting a Gmail label leaves its mail in All Mail. Deleting a folder deletes what is in it, so
/// its mail moves to Archive first, and the folder is kept if anything is still in it.
pub async fn delete_label(
    scope: &mut SyncScope<'_>,
    label_id: &LabelId,
) -> Result<ThreadChanges, MailError> {
    let FoundLabel {
        label, mailboxes, ..
    } = find_label(scope, label_id).await?;

    if scope.dialect == DialectKind::Gmail {
        scope.session.delete_mailbox(&label.path).await?;

        // The label comes off cached mail when the server's list no longer has it, which discovery
        // reads: not because its deletion was asked.
        return Ok(discover_mailboxes(scope).await?.changes);
    }

    let archive = mailboxes
        .iter()
        .find(|mailbox| mailbox.role == MailboxRole::Archive && mailbox.selectable);

    let Some(archive) = archive else {
        return Err(scope.refusal("This account has no Archive folder to keep the label's mail in"));
    };

    // The folder's mail is listed and moved under one UIDVALIDITY, the one the server gives now:
    // its UIDs are read here, not taken from the cache.
    let uid_validity = scope.session.status(&label.path).await?.uid_validity;
    let uids = scope
        .session
        .search(&label.path, uid_validity, &MailboxSearch::All)
        .await?;

    if !uids.is_empty() {
        scope
            .session
            .move_messages(&label.path, uid_validity, &uids, &archive.path)
            .await?;
    }

    if scope.session.status(&label.path).await?.messages > 0 {
        return Err(scope.refusal("New mail arrived in this folder, so it was kept"));
    }

    scope.session.delete_mailbox(&label.path).await?;
    // The archived copies are cached before discovery forgets the folder's, so the messages keep
    // their ids and bodies.
    let archived = refresh_mailboxes(scope, &[&archive.path]).await?;
    let discovery = discover_mailboxes(scope).await?;

    Ok(merge_thread_changes([archived, discovery.changes]))
}
