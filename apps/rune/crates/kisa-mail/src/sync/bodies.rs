//! Downloading the text of messages, never their attachments.

use std::collections::{BTreeMap, HashMap, HashSet};

use kisa_text::otp::OTP_TOKEN_HEADER;

use crate::errors::MailError;
use crate::headers::{HeaderBlock, parse_header_block};
use crate::ids::{MessageId, ThreadId, Uid, UidValidity};
use crate::mime_structure::{MimeLimits, plan_message_structure};
use crate::session::{FetchFields, FetchedMessage, HeaderFields, UidSelection};
use crate::store::{
    BodyCandidate, BodyCandidateQuery, MessageBodies, MessageStructure, ThreadChanges,
};
use crate::sync::SyncScope;
use crate::text_decoding::decode_text_part;

/// Messages per body fetch; bodies are larger, so batches stay small.
pub const BODY_BATCH_SIZE: u32 = 25;

/// Header fields kept with a body: sender branding reads the receiving server's authentication
/// results, and replies, unsubscribe and code copying read the rest. Asking for named fields also
/// bounds what a sender can make Kisa download.
pub const BODY_HEADER_FIELDS: [&str; 10] = [
    "authentication-results",
    "bimi-selector",
    "in-reply-to",
    "list-id",
    "list-unsubscribe",
    "list-unsubscribe-post",
    "message-id",
    OTP_TOKEN_HEADER,
    "references",
    "reply-to",
];

/// The copies one fetch can name together: those of one mailbox under one UIDVALIDITY, each with
/// the message it is cached as.
type Sources<'a> = BTreeMap<(&'a str, UidValidity), BTreeMap<Uid, &'a MessageId>>;

/// A described message, with what to fetch of it.
struct PlannedMessage {
    block: HeaderBlock,
    message_id: MessageId,
    structure: MessageStructure,
    uid: Uid,
}

/// Downloads structure, the kept header fields and the text parts of each candidate, never its
/// attachments. A message the server no longer has is skipped; the next sync removes it. `None`
/// when no body was stored, so a batch that cannot make progress is not mistaken for work.
pub async fn fetch_bodies(
    scope: &mut SyncScope<'_>,
    candidates: &[BodyCandidate],
) -> Result<Option<ThreadChanges>, MailError> {
    let mut sources = Sources::new();

    for candidate in candidates {
        sources
            .entry((&candidate.mailbox_path, candidate.uid_validity))
            .or_default()
            .insert(candidate.uid, &candidate.message_id);
    }

    let mut bodies = Vec::new();

    // What comes back is saved under the cached message's id, so in a mailbox rebuilt since, where
    // the UID is other mail, nothing may be fetched: the fetch carries the UIDVALIDITY the copies
    // were cached under.
    for ((path, uid_validity), message_ids) in sources {
        let planned = describe(scope, path, uid_validity, &message_ids, &mut bodies).await?;

        for (sections, members) in by_sections(planned) {
            let parts = fetch_parts(scope, path, uid_validity, sections, &members).await?;
            let gone = gone_since(scope, path, uid_validity, &members, &parts).await?;

            for member in members {
                if !gone.contains(&member.uid) {
                    let sections = parts.get(&member.uid);
                    bodies.push(to_bodies(member, sections));
                }
            }
        }
    }

    if bodies.is_empty() {
        return Ok(None);
    }

    scope
        .store
        .save_bodies(&scope.account_id, bodies)
        .await
        .map(Some)
}

/// Reads how each message is put together. One the server will not describe goes to `bodies` as
/// failed.
async fn describe(
    scope: &mut SyncScope<'_>,
    path: &str,
    uid_validity: UidValidity,
    message_ids: &BTreeMap<Uid, &MessageId>,
    bodies: &mut Vec<MessageBodies>,
) -> Result<Vec<PlannedMessage>, MailError> {
    let fields = FetchFields {
        headers: HeaderFields::Named(BODY_HEADER_FIELDS.map(str::to_owned).to_vec()),
        structure: true,
        ..FetchFields::default()
    };
    let selection = UidSelection::Uids(message_ids.keys().copied().collect());
    let described = scope
        .session
        .fetch(path, uid_validity, &selection, &fields, None)
        .await?;
    let mut planned = Vec::with_capacity(described.len());

    for message in described {
        // A server may also report messages nobody asked for.
        let Some(&message_id) = message_ids.get(&message.uid) else {
            continue;
        };
        let block = message
            .headers
            .as_deref()
            .map(parse_header_block)
            .unwrap_or_default();

        match &message.structure {
            Some(structure) => planned.push(PlannedMessage {
                block,
                message_id: message_id.clone(),
                structure: plan_message_structure(structure, MimeLimits::default()),
                uid: message.uid,
            }),
            None => bodies.push(failed_body(message_id.clone(), block)),
        }
    }

    Ok(planned)
}

/// Messages whose text is in the same sections, which one fetch can read.
fn by_sections(planned: Vec<PlannedMessage>) -> BTreeMap<Vec<String>, Vec<PlannedMessage>> {
    let mut groups: BTreeMap<Vec<String>, Vec<PlannedMessage>> = BTreeMap::new();

    for message in planned {
        let sections = message
            .structure
            .bodies
            .iter()
            .map(|part| part.section.clone())
            .collect();
        groups.entry(sections).or_default().push(message);
    }

    groups
}

type Sections = BTreeMap<String, Vec<u8>>;

async fn fetch_parts(
    scope: &mut SyncScope<'_>,
    path: &str,
    uid_validity: UidValidity,
    sections: Vec<String>,
    members: &[PlannedMessage],
) -> Result<HashMap<Uid, Sections>, MailError> {
    if sections.is_empty() {
        return Ok(HashMap::new());
    }

    let selection = UidSelection::Uids(members.iter().map(|member| member.uid).collect());
    let fields = FetchFields {
        sections,
        ..FetchFields::default()
    };
    let fetched = scope
        .session
        .fetch(path, uid_validity, &selection, &fields, None)
        .await?;

    Ok(fetched
        .into_iter()
        .map(|FetchedMessage { uid, sections, .. }| (uid, sections.unwrap_or_default()))
        .collect())
}

/// The messages that left the mailbox after they were described. One that moved has its text where
/// it is now, and stays pending until the next sync has found it there. Asked, since a server that
/// will not serve a message's text may answer the same way.
async fn gone_since(
    scope: &mut SyncScope<'_>,
    path: &str,
    uid_validity: UidValidity,
    members: &[PlannedMessage],
    parts: &HashMap<Uid, Sections>,
) -> Result<HashSet<Uid>, MailError> {
    let mut missing: HashSet<Uid> = members
        .iter()
        .filter(|member| !member.structure.bodies.is_empty() && !parts.contains_key(&member.uid))
        .map(|member| member.uid)
        .collect();

    if missing.is_empty() {
        return Ok(missing);
    }

    let selection = UidSelection::Uids(missing.iter().copied().collect());
    let present = scope
        .session
        .fetch(
            path,
            uid_validity,
            &selection,
            &FetchFields::default(),
            None,
        )
        .await?;

    for message in present {
        missing.remove(&message.uid);
    }

    Ok(missing)
}

fn to_bodies(member: PlannedMessage, sections: Option<&Sections>) -> MessageBodies {
    let parts = &member.structure.bodies;
    let content = |section: &str| sections.and_then(|sections| sections.get(section));

    if !parts.is_empty() && !parts.iter().any(|part| content(&part.section).is_some()) {
        // Described, but none of its text came back: saved as it is, a blank body would pass for
        // the message for good. Marked failed so the background queue moves past it rather than
        // asking again at its head forever; opening the conversation tries it again. A message some
        // of whose parts came back keeps those: a server that cannot serve one part would otherwise
        // leave the message with no text at all.
        return failed_body(member.message_id, member.block);
    }

    let mut html = Vec::new();
    let mut text = Vec::new();

    for part in parts {
        if let Some(bytes) = content(&part.section) {
            let decoded =
                decode_text_part(bytes, part.encoding.as_deref(), part.charset.as_deref());
            let rendition = if part.mime_type == "text/html" {
                &mut html
            } else {
                &mut text
            };
            rendition.push(decoded);
        }
    }

    MessageBodies {
        failed: false,
        headers: member.block.headers,
        headers_truncated: member.block.truncated,
        html: (!html.is_empty()).then(|| html.join("\n")),
        message_id: member.message_id,
        structure: Some(member.structure),
        text: (!text.is_empty()).then(|| text.join("\n\n")),
    }
}

fn failed_body(message_id: MessageId, block: HeaderBlock) -> MessageBodies {
    MessageBodies {
        failed: true,
        headers: block.headers,
        headers_truncated: block.truncated,
        html: None,
        message_id,
        structure: None,
        text: None,
    }
}

/// Downloads the next batch of missing bodies, newest first, of mail received since
/// `received_after` when it is given. `None` when there was nothing to store.
pub async fn body_step(
    scope: &mut SyncScope<'_>,
    received_after: Option<kisa_contracts::EpochMs>,
) -> Result<Option<ThreadChanges>, MailError> {
    let candidates = scope
        .store
        .body_candidates(
            &scope.account_id,
            BodyCandidateQuery {
                limit: BODY_BATCH_SIZE,
                received_after,
                message_ids: None,
            },
        )
        .await?;

    fetch_bodies(scope, &candidates).await
}

/// Foreground: every missing body of one conversation.
pub async fn load_thread_bodies(
    scope: &mut SyncScope<'_>,
    thread_id: &ThreadId,
) -> Result<ThreadChanges, MailError> {
    let candidates = scope
        .store
        .thread_body_candidates(&scope.account_id, thread_id)
        .await?;

    Ok(fetch_bodies(scope, &candidates).await?.unwrap_or_default())
}
