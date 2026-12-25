//! Actions that were saved, and may be carried out long after or begun more than once.
//!
//! The answer to a command can be lost after the server did part of it or all. What tells how far it
//! got is where the copies were before: see [`KnownCopy`].

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use super::copies::ActionContext;
use super::{ThreadAction, action_context, apply_in, refresh_mailboxes, takes_out_of_folder};
use crate::errors::MailError;
use crate::ids::{LabelId, MailboxRole, MessageId, SystemLabel, Uid, UidValidity};
use crate::store::{CopyOrigin, DialectKind, TakenCopies, ThreadChanges, ThreadLocation};
use crate::sync::{SyncScope, merge_thread_changes, settle};

/// Where a copy of a message was before an action. Stored with the action, so its serialized form must
/// stay readable.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct KnownCopy {
    pub mailbox_path: String,
    pub message_id: MessageId,
    pub uid: Uid,
    pub uid_validity: UidValidity,
}

impl From<&ThreadLocation> for KnownCopy {
    fn from(copy: &ThreadLocation) -> Self {
        Self {
            mailbox_path: copy.mailbox_path.clone(),
            message_id: copy.message_id.clone(),
            uid: copy.uid,
            uid_validity: copy.uid_validity,
        }
    }
}

/// What else there was before an action. Stored with it as well, once the server is asked.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Found {
    /// How each mailbox was numbered.
    pub mailboxes: HashMap<String, UidValidity>,
    /// Where the copies were that an action to take back moved. The store forgets that once they are
    /// back, and when Kisa quits.
    pub origins: HashMap<MessageId, TakenCopies>,
    /// The messages that were already as the action wants them. Undo leaves them so.
    pub untouched: Vec<MessageId>,
}

/// An action as it was saved. It names messages and not conversations: mail that arrived meanwhile is
/// none of what the user acted on.
#[derive(Clone, Copy, Debug)]
pub struct SavedAction<'a> {
    pub action: &'a ThreadAction,
    pub found: &'a Found,
    /// The copies before the server was first asked, or until then those when the user acted.
    pub known: &'a [KnownCopy],
    pub message_ids: &'a [MessageId],
    /// The server was asked before, and how that ended is not known.
    pub was_begun: bool,
}

/// What came of a saved action. Each says what changed in the cache.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Applied {
    Done(ThreadChanges),
    /// A mailbox was numbered afresh and has not been read far enough to find its mail again. Nothing
    /// was asked of the server.
    NotFoundYet(ThreadChanges),
    /// `begin` said not to go on.
    TakenBack(ThreadChanges),
}

enum End {
    Done,
    NotFoundYet,
    TakenBack,
}

/// Applies a saved action, or what is left of it. `begin` hears of what there is right before the
/// server is first asked to change anything, and says whether to go on.
///
/// If it was begun before, what it can have touched is read first, so that no message is filed twice,
/// and finding nothing left to do is no refusal.
pub async fn apply_saved_action<F>(
    scope: &mut SyncScope<'_>,
    saved: SavedAction<'_>,
    begin: impl FnOnce(Vec<KnownCopy>, Found) -> F + Send,
) -> Result<Applied, MailError>
where
    F: Future<Output = Result<bool, MailError>> + Send,
{
    let mut steps = Vec::new();

    match carry_out(scope, saved, begin, &mut steps).await {
        Ok(end) => {
            let changes = merge_thread_changes(steps);

            Ok(match end {
                End::Done => Applied::Done(changes),
                End::NotFoundYet => Applied::NotFoundYet(changes),
                End::TakenBack => Applied::TakenBack(changes),
            })
        }
        // What the steps before took in is in the cache, and nothing else would show it.
        Err(failure) => settle(scope.observer, steps, Err(failure))
            .await
            .map(Applied::Done),
    }
}

async fn carry_out<F>(
    scope: &mut SyncScope<'_>,
    saved: SavedAction<'_>,
    begin: impl FnOnce(Vec<KnownCopy>, Found) -> F + Send,
    steps: &mut Vec<ThreadChanges>,
) -> Result<End, MailError>
where
    F: Future<Output = Result<bool, MailError>> + Send,
{
    let mut touched = Vec::new();

    if saved.was_begun {
        touched = touched_by(scope, &saved).await?;
    } else if takes_out_of_folder(scope.dialect, saved.action) {
        let context = action_context(scope, saved.message_ids).await?;
        touched.extend(context.holding().into_iter().map(str::to_owned));
    }

    if !touched.is_empty() {
        steps.push(refresh(scope, &touched).await?);
    }

    let mut context = action_context(scope, saved.message_ids).await?;

    if context.has_lost_sight_of(saved.known) {
        return Ok(End::NotFoundYet);
    }

    if saved.was_begun {
        let numbered = &saved.found.mailboxes;
        context.before = Some(saved.known.to_vec());
        context.origins.extend(saved.found.origins.clone());

        // A copy that an earlier attempt filed there would be missed, and filed once more. An older
        // app did not note how the mailboxes were numbered.
        if touched.iter().any(|path| {
            context.is_read_afresh(path, numbered.get(path))
                || (numbered.is_empty() && context.is_still_read(path))
        }) || (context.has_missed(saved.message_ids) && context.may_hold_unread(numbered))
        {
            return Ok(End::NotFoundYet);
        }

        if is_done(scope.dialect, &context, saved.action) {
            return Ok(End::Done);
        }
    }

    let mut copies: Vec<_> = context.locations.iter().map(KnownCopy::from).collect();
    // One that sync has seen leave its mailbox, and has not found again yet.
    copies.extend(
        saved
            .known
            .iter()
            .filter(|known| {
                !context
                    .locations
                    .iter()
                    .any(|copy| copy.message_id == known.message_id)
            })
            .cloned(),
    );
    let before = context.before.clone().unwrap_or_else(|| copies.clone());
    let found = context.found(saved.action);

    if !begin(copies, found.clone()).await? {
        return Ok(End::TakenBack);
    }

    match apply_in(scope, &context, saved.action).await {
        Ok(changes) => steps.push(changes),
        Err(failure) => {
            // The server may have done a part before it refused the rest. The cache has to say so, or
            // the part would be taken for not done, and Undo for not needed.
            if !is_out_of_reach(&failure) {
                let touched = touched_by(scope, &saved).await?;
                steps.push(refresh(scope, &touched).await?);
            }

            return Err(failure);
        }
    }

    // These are to leave copies gone that arrive nowhere.
    if *saved.action == ThreadAction::DeleteForever
        || takes_out_of_folder(scope.dialect, saved.action)
    {
        return Ok(End::Done);
    }

    look_for_missed(scope, &saved, before, &found, steps).await
}

/// Finishes an action on mail that something else moved first. Servers pass over a UID that is gone
/// without a word, so its copy is missing where it was and did not arrive anywhere the action reads.
/// Every mailbox is read, and the action made on what was found. If it can be in one that sync has yet
/// to read, or to hear of, the action waits for that. Otherwise it is gone.
async fn look_for_missed(
    scope: &mut SyncScope<'_>,
    saved: &SavedAction<'_>,
    before: Vec<KnownCopy>,
    found: &Found,
    steps: &mut Vec<ThreadChanges>,
) -> Result<End, MailError> {
    let mut context = action_context(scope, saved.message_ids).await?;
    context.before = Some(saved.known.to_vec());

    if !context.has_missed(saved.message_ids) {
        return Ok(End::Done);
    }

    let everywhere: Vec<_> = context
        .mailboxes
        .iter()
        .map(|mailbox| mailbox.path.clone())
        .collect();
    steps.push(refresh(scope, &everywhere).await?);
    context = action_context(scope, saved.message_ids).await?;
    context.before = Some(saved.known.to_vec());

    if context.has_missed(saved.message_ids) {
        let listed = scope.session.list_mailboxes().await?;
        let is_unheard_of = scope
            .dialect
            .synced_mailboxes(&listed)
            .into_iter()
            .any(|mailbox| {
                context
                    .mailbox(&mailbox.path)
                    .is_none_or(|known| !known.synced)
            });

        if is_unheard_of || context.may_hold_unread(&found.mailboxes) {
            return Ok(End::NotFoundYet);
        }
    }

    context.before = Some(before);
    context.origins.extend(found.origins.clone());

    if !is_done(scope.dialect, &context, saved.action) {
        steps.push(apply_in(scope, &context, saved.action).await?);
    }

    Ok(End::Done)
}

/// Nothing more can be asked of the server now, and the action is tried again.
fn is_out_of_reach(failure: &MailError) -> bool {
    matches!(
        failure,
        MailError::Auth { .. } | MailError::Connection { .. } | MailError::Throttled { .. }
    )
}

async fn refresh(scope: &mut SyncScope<'_>, paths: &[String]) -> Result<ThreadChanges, MailError> {
    let paths: Vec<&str> = paths.iter().map(String::as_str).collect();

    refresh_mailboxes(scope, &paths).await
}

/// The mailboxes that an attempt can have touched.
async fn touched_by(
    scope: &mut SyncScope<'_>,
    saved: &SavedAction<'_>,
) -> Result<Vec<String>, MailError> {
    let context = action_context(scope, saved.message_ids).await?;
    let mut touched: HashSet<&str> = context
        .locations
        .iter()
        .map(|copy| copy.mailbox_path.as_str())
        .chain(saved.known.iter().map(|copy| copy.mailbox_path.as_str()))
        .collect();
    touched.extend(
        context
            .mailboxes
            .iter()
            .filter(|mailbox| {
                matches!(
                    mailbox.role,
                    MailboxRole::Archive
                        | MailboxRole::Inbox
                        | MailboxRole::Junk
                        | MailboxRole::Trash
                )
            })
            .map(|mailbox| mailbox.path.as_str()),
    );

    if let ThreadAction::SetLabel { label_id, .. } = saved.action
        && let Some(mailbox) = context.label_mailbox(scope.dialect, label_id)
    {
        touched.insert(&mailbox.path);
    }

    // Undo puts copies back where they came from.
    if *saved.action == ThreadAction::MoveToInbox {
        touched.extend(
            context
                .origins
                .values()
                .chain(saved.found.origins.values())
                .flat_map(|taken| taken.origins.iter().map(String::as_str)),
        );
    }

    Ok(touched.into_iter().map(str::to_owned).collect())
}

/// Whether nothing is left of an action that refuses to begin when there is nothing for it to do.
fn is_done(dialect: DialectKind, context: &ActionContext, action: &ThreadAction) -> bool {
    match action {
        ThreadAction::DeleteForever => context.discarded().next().is_none(),
        ThreadAction::MoveToSpam => {
            context.copies_in(MailboxRole::Junk).next().is_some()
                && context
                    .copies_outside(MailboxRole::Junk)
                    .all(super::copies::is_own_copy)
        }
        ThreadAction::SetLabel {
            label_id,
            applied: true,
        } if dialect != DialectKind::Gmail && *label_id == SystemLabel::Inbox => {
            context.copies_in(MailboxRole::Archive).next().is_none()
        }
        _ => false,
    }
}

impl ActionContext {
    /// Whether a copy known from before is missing only because its mailbox was numbered afresh and is
    /// still being read.
    fn has_lost_sight_of(&self, known: &[KnownCopy]) -> bool {
        known.iter().any(|copy| {
            self.is_read_afresh(&copy.mailbox_path, Some(&copy.uid_validity)) && {
                let before = known
                    .iter()
                    .filter(|other| {
                        other.message_id == copy.message_id
                            && other.mailbox_path == copy.mailbox_path
                    })
                    .count();

                self.held_in(&copy.message_id, &copy.mailbox_path).len() < before
            }
        })
    }

    /// Whether a mailbox was numbered afresh since it was numbered by `before`, and has not been read
    /// to its end again.
    fn is_read_afresh(&self, path: &str, before: Option<&UidValidity>) -> bool {
        before.is_some_and(|before| {
            self.mailbox(path).is_some_and(|mailbox| {
                mailbox.synced
                    && mailbox.uid_validity != Some(*before)
                    && mailbox.skeleton_floor != Some(1)
            })
        })
    }

    /// What is worth knowing later about how things were.
    fn found(&self, action: &ThreadAction) -> Found {
        let is_labelled = |message_id: &MessageId, label_id: &LabelId| {
            self.locations
                .iter()
                .any(|copy| copy.message_id == *message_id && copy.label_ids.contains(label_id))
        };
        let holds = |message_id: &MessageId, is_target: &dyn Fn(&ThreadLocation) -> bool| {
            self.locations
                .iter()
                .any(|copy| copy.message_id == *message_id && is_target(copy))
        };
        let message_ids: HashSet<&MessageId> =
            self.locations.iter().map(|copy| &copy.message_id).collect();
        let role = |copy: &ThreadLocation| self.role_of(&copy.mailbox_path);
        let untouched = message_ids
            .into_iter()
            .filter(|id| match action {
                ThreadAction::SetLabel { label_id, applied } => {
                    is_labelled(id, label_id) == *applied
                }
                ThreadAction::Trash => !holds(id, &|copy| role(copy) != MailboxRole::Trash),
                ThreadAction::MoveToSpam => !holds(id, &|copy| {
                    role(copy) != MailboxRole::Junk && !super::copies::is_own_copy(copy)
                }),
                ThreadAction::MoveToInbox => {
                    !holds(id, &|copy| self.is_discarded(&copy.mailbox_path))
                }
                ThreadAction::DeleteForever | ThreadAction::SetRead { .. } => false,
            })
            .cloned()
            .collect();

        Found {
            origins: self.origins.clone(),
            untouched,
            mailboxes: self
                .mailboxes
                .iter()
                .filter_map(|mailbox| Some((mailbox.path.clone(), mailbox.uid_validity?)))
                .collect(),
        }
    }

    /// Whether sync has yet to read a mailbox to its end for the first time, or again.
    fn is_still_read(&self, path: &str) -> bool {
        self.mailbox(path)
            .is_some_and(|mailbox| mailbox.synced && mailbox.skeleton_floor != Some(1))
    }

    /// Whether mail can have come to a mailbox without the cache knowing: to one that is new since the
    /// mailboxes were `numbered`, or was numbered afresh, and is still being read. What comes to any
    /// other is read at once.
    fn may_hold_unread(&self, numbered: &HashMap<String, UidValidity>) -> bool {
        self.mailboxes.iter().any(|mailbox| {
            self.is_still_read(&mailbox.path)
                && numbered.get(&mailbox.path) != mailbox.uid_validity.as_ref()
        })
    }

    fn held_in(&self, message_id: &MessageId, path: &str) -> Vec<&ThreadLocation> {
        self.locations
            .iter()
            .filter(|now| now.message_id == *message_id && now.mailbox_path == path)
            .collect()
    }

    /// What became of a message's copies in one mailbox since `before`: those that arrived, and how
    /// many left. After the mailbox was numbered afresh, UIDs say nothing about which is which, only
    /// how many there are and which came last.
    fn since(
        &self,
        before: &[KnownCopy],
        message_id: &MessageId,
        path: &str,
    ) -> (Vec<&ThreadLocation>, usize) {
        let known: Vec<_> = before
            .iter()
            .filter(|copy| copy.message_id == *message_id && copy.mailbox_path == path)
            .collect();
        let mut now = self.held_in(message_id, path);
        let is_numbered_afresh = self.mailbox(path).is_some_and(|mailbox| {
            known
                .iter()
                .any(|copy| mailbox.uid_validity != Some(copy.uid_validity))
        });

        if is_numbered_afresh {
            now.sort_by_key(|copy| copy.uid);
            let left = known.len().saturating_sub(now.len());

            return (now.split_off(known.len().min(now.len())), left);
        }

        let present: Vec<_> = now.iter().map(|copy| KnownCopy::from(*copy)).collect();
        let left = known.iter().filter(|copy| !present.contains(copy)).count();
        now.retain(|copy| !known.contains(&&KnownCopy::from(*copy)));

        (now, left)
    }

    /// The copies of a message that came to be since the action was first begun.
    pub(super) fn arrived_since(&self, message_id: &MessageId) -> Vec<&ThreadLocation> {
        let Some(before) = &self.before else {
            return Vec::new();
        };
        let paths: HashSet<&str> = self
            .locations
            .iter()
            .map(|copy| copy.mailbox_path.as_str())
            .collect();

        paths
            .into_iter()
            .flat_map(|path| self.since(before, message_id, path).0)
            .collect()
    }

    /// How many copies of a message left the mailboxes `is_source` names since the action was first
    /// begun.
    pub(super) fn left_since(
        &self,
        message_id: &MessageId,
        is_source: impl Fn(&str) -> bool,
    ) -> usize {
        let Some(before) = &self.before else {
            return 0;
        };
        let paths: HashSet<&str> = before
            .iter()
            .map(|copy| copy.mailbox_path.as_str())
            .filter(|path| is_source(path))
            .collect();

        paths
            .into_iter()
            .map(|path| self.since(before, message_id, path).1)
            .sum()
    }

    /// Whether a copy of one of the messages left and none came in its place.
    fn has_missed(&self, message_ids: &[MessageId]) -> bool {
        message_ids.iter().any(|message_id| {
            self.left_since(message_id, |_| true) > self.arrived_since(message_id).len()
        })
    }

    /// Without `MOVE`, a copy is filed in its new place and then removed from the old one. Splits the
    /// copies to move into those an earlier attempt has filed already, which are only to be removed,
    /// and the rest.
    pub(super) fn split_filed<'a>(
        &self,
        targets: Vec<&'a ThreadLocation>,
        destination: &str,
        is_source: impl Fn(&str) -> bool,
    ) -> (Vec<&'a ThreadLocation>, Vec<&'a ThreadLocation>) {
        if self.before.is_none() {
            return (Vec::new(), targets);
        }

        let mut filed: HashMap<&MessageId, usize> = HashMap::new();

        targets.into_iter().partition(|copy| {
            let left = filed.entry(&copy.message_id).or_insert_with(|| {
                let arrived = self
                    .arrived_since(&copy.message_id)
                    .into_iter()
                    .filter(|now| now.mailbox_path == destination)
                    .count();

                arrived.saturating_sub(self.left_since(&copy.message_id, &is_source))
            });
            let is_filed = *left > 0;
            *left = left.saturating_sub(1);

            is_filed
        })
    }

    /// Where the copies were that the action takes, from the mailboxes `is_source` names: before it was
    /// first begun, if this is not the first time.
    pub(super) fn origins_of(
        &self,
        targets: &[&ThreadLocation],
        is_source: impl Fn(&str) -> bool,
    ) -> Vec<CopyOrigin> {
        match &self.before {
            Some(before) => before
                .iter()
                .filter(|copy| is_source(&copy.mailbox_path))
                .map(|copy| CopyOrigin {
                    mailbox_path: copy.mailbox_path.clone(),
                    message_id: copy.message_id.clone(),
                })
                .collect(),
            None => targets
                .iter()
                .map(|copy| CopyOrigin {
                    mailbox_path: copy.mailbox_path.clone(),
                    message_id: copy.message_id.clone(),
                })
                .collect(),
        }
    }
}
