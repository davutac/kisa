//! Sending a message: who it goes to, handing it to the server, and the copy in Sent.

use std::sync::Arc;
use std::time::Duration;

use jiff::tz::TimeZone;
use kisa_contracts::{
    AccountId, AccountProvider, AttentionReason, HtmlAndText, MAX_OUTGOING_ATTACHMENT_BYTES,
    MessageId, ReplyAction, ThreadKey, ThreadMessage, fallback, redacted_debug,
};
use kisa_db::rusqlite::{OptionalExtension, params};
use kisa_db::{Db, StoreError};
use kisa_engine::ports::SignIns;
use kisa_engine::{AccountSession, Engine, EngineError, SyncSource};
use kisa_mail::attachments::fetch_attachment;
use kisa_mail::headers::parse_message_ids;
use kisa_mail::ids::MailboxRole;
use kisa_mail::mutations::refresh_mailboxes;
use kisa_mail::session::{ImapAuth, MailboxSearch};
use kisa_mail::smtp::{HandOverPermit, SmtpSendRequest, SmtpTransport};
use kisa_mail::store::{MailAccount, MailStore, ThreadChanges};
use kisa_mail::{Fut, MailError};
use kisa_store::message_content::StoredMailAttachment;
use kisa_store::reads::{Conversation, read_conversation};
use kisa_store::sql::Id;
use kisa_text::address::parse_mailbox;

use crate::outgoing_message::{
    ComposedMessage, OutgoingAddress, OutgoingAttachment, OutgoingMessage, QuotedMessage,
    compose_message, forward_body, forward_subject, is_sendable_address, new_message_id,
    reply_body, reply_subject,
};
use crate::scheduled::{DeliveryFailure, HandOver, NotSent, ScheduledDelivery, SentLookup};

/// When Sent is read again for a provider that files the copy itself a moment after taking the
/// message, counted from the send.
const LATE_COPY_AFTER: [Duration; 2] = [Duration::from_secs(3), Duration::from_secs(15)];

/// A new message with everything it needs to be sent: files read, signature in place.
#[derive(Clone)]
pub struct NewMail {
    pub account_id: AccountId,
    pub attachments: Vec<OutgoingAttachment>,
    pub body: HtmlAndText,
    /// A message keeps one through every attempt, so that it can be looked for in sent mail. `None`
    /// gives it a new one.
    pub message_id: Option<String>,
    pub recipients: Recipients,
    pub subject: String,
}

redacted_debug!(NewMail { account_id });

/// A reply or a forward, with everything it needs from the user.
#[derive(Clone)]
pub struct ReplyMail {
    pub action: ReplyAction,
    /// What the user attached. A forward adds the original's.
    pub attachments: Vec<OutgoingAttachment>,
    pub body: HtmlAndText,
    /// The message it is about.
    pub message_id: MessageId,
    pub recipients: Recipients,
    /// See [`NewMail::message_id`].
    pub rfc_message_id: Option<String>,
    pub thread: ThreadKey,
}

redacted_debug!(ReplyMail { action, thread });

/// A message that is due.
#[derive(Clone, Debug)]
pub enum OutgoingMail {
    New(NewMail),
    Reply(ReplyMail),
}

#[derive(Clone, Default)]
pub struct Recipients {
    pub bcc: Vec<OutgoingAddress>,
    pub cc: Vec<OutgoingAddress>,
    pub to: Vec<OutgoingAddress>,
}

/// Why a message cannot be sent to those it names, displayed as the sentence for the user.
#[derive(Clone, PartialEq, Eq, thiserror::Error)]
pub enum RecipientsError {
    #[error("Add at least one recipient before sending")]
    None,
    #[error("Invalid recipient address: {0}")]
    Invalid(String),
}

/// Leaves out the address.
impl std::fmt::Debug for RecipientsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::None => "None",
            Self::Invalid(_) => "Invalid",
        })
    }
}

impl Recipients {
    pub fn parse(to: &[String], cc: &[String], bcc: &[String]) -> Result<Self, RecipientsError> {
        let recipients = Self {
            bcc: parse_all(bcc)?,
            cc: parse_all(cc)?,
            to: parse_all(to)?,
        };

        if recipients.to.is_empty() && recipients.cc.is_empty() && recipients.bcc.is_empty() {
            return Err(RecipientsError::None);
        }

        Ok(recipients)
    }
}

fn parse_all(values: &[String]) -> Result<Vec<OutgoingAddress>, RecipientsError> {
    values
        .iter()
        .map(|value| {
            parse_mailbox(value)
                .filter(|mailbox| is_sendable_address(&mailbox.address))
                .map(|mailbox| OutgoingAddress {
                    address: mailbox.address,
                    name: mailbox.name,
                })
                .ok_or_else(|| RecipientsError::Invalid(value.clone()))
        })
        .collect()
}

/// A message as it goes over the wire, with what signs in for it.
pub struct WrittenMail {
    account: MailAccount,
    auth: ImapAuth,
    composed: Arc<ComposedMessage>,
}

/// Hands messages to mail servers and sees that Sent keeps a copy.
#[derive(Clone)]
pub struct MailSender {
    db: Db,
    engine: Engine,
    sign_ins: Arc<dyn SignIns>,
    smtp: Arc<dyn SmtpTransport>,
}

/// Who keeps the copy of a sent message in Sent. The one place to change after trying a provider
/// for real.
enum SentCopyFiler {
    /// The provider files what its SMTP server accepted.
    Server,
    /// Kisa appends a copy at once, unless one is already there.
    Kisa,
    /// The server files it a moment later under a Message-ID of its own. Kisa cannot find it by
    /// the one it sent and must not add one: tried on Outlook.com, that left two.
    ServerLater,
}

fn sent_copy_filer(provider: AccountProvider) -> SentCopyFiler {
    match provider {
        AccountProvider::Gmail => SentCopyFiler::Server,
        AccountProvider::Icloud | AccountProvider::Imap => SentCopyFiler::Kisa,
        AccountProvider::Outlook => SentCopyFiler::ServerLater,
    }
}

impl MailSender {
    /// `db` and `sign_ins` are the engine's.
    pub fn new(
        engine: Engine,
        db: Db,
        smtp: Arc<dyn SmtpTransport>,
        sign_ins: Arc<dyn SignIns>,
    ) -> Self {
        Self {
            db,
            engine,
            sign_ins,
            smtp,
        }
    }

    /// Writes a message out and signs in for it. Whatever goes wrong here, nothing was sent, and it
    /// does no harm to stop in the middle.
    pub async fn write(&self, mail: OutgoingMail) -> Result<WrittenMail, EngineError> {
        let (account, composed) = match mail {
            OutgoingMail::New(mail) => self.compose_new(mail).await?,
            OutgoingMail::Reply(mail) => self.compose_reply(mail).await?,
        };
        let auth = self.sign_ins.resolve(&account).await?;

        Ok(WrittenMail {
            account,
            auth,
            composed: Arc::new(composed),
        })
    }

    async fn compose_new(
        &self,
        mail: NewMail,
    ) -> Result<(MailAccount, ComposedMessage), EngineError> {
        let account = self.engine.require_account(&mail.account_id).await?;
        let from = self.sender_of(&account).await?;
        let message_id = message_id_for(&account, mail.message_id.as_deref());
        let composed = compose_message(&OutgoingMessage {
            attachments: mail.attachments,
            bcc: mail.recipients.bcc,
            body: mail.body,
            cc: mail.recipients.cc,
            date: jiff::Timestamp::now(),
            from,
            in_reply_to: None,
            message_id,
            references: Vec::new(),
            subject: mail.subject,
            to: mail.recipients.to,
        });

        Ok((account, composed))
    }

    /// Only ever about the message the user saw. Another of the conversation has another author, other
    /// text, and in a forward other files.
    async fn compose_reply(
        &self,
        mail: ReplyMail,
    ) -> Result<(MailAccount, ComposedMessage), EngineError> {
        let account = self.engine.require_account(&mail.thread.account_id).await?;
        let from = self.sender_of(&account).await?;
        let key = self
            .thread_of(&account.account_id, &mail.message_id)
            .await?
            .ok_or(EngineError::ConversationGone)?;
        let Conversation {
            thread, sources, ..
        } = self.conversation(&key).await?;
        let (target, source) = thread
            .messages
            .iter()
            .zip(&sources)
            .find(|(message, _)| message.id == mail.message_id)
            .ok_or(EngineError::ConversationGone)?;
        let (in_reply_to, references) = self.threading(&account.account_id, target).await?;
        let is_forward = mail.action == ReplyAction::Forward;
        let mut attachments = if is_forward {
            self.original_attachments(&account, &target.id, &source.attachments)
                .await?
        } else {
            Vec::new()
        };
        attachments.extend(mail.attachments);
        let total: usize = attachments.iter().map(|file| file.bytes.len()).sum();

        if total as u64 > MAX_OUTGOING_ATTACHMENT_BYTES {
            return Err(EngineError::Mail(MailError::Protocol {
                account_id: account.account_id,
                message: "The attachments are too large to send".to_owned(),
            }));
        }

        let quoted = QuotedMessage::from(target);
        let time_zone = TimeZone::system();
        let (body, subject) = if is_forward {
            (
                forward_body(&mail.body, quoted, &time_zone),
                forward_subject(&target.subject),
            )
        } else {
            (
                reply_body(&mail.body, quoted, &time_zone),
                reply_subject(&target.subject),
            )
        };
        let composed = compose_message(&OutgoingMessage {
            attachments,
            bcc: mail.recipients.bcc,
            body,
            cc: mail.recipients.cc,
            date: jiff::Timestamp::now(),
            from,
            in_reply_to,
            message_id: message_id_for(&account, mail.rfc_message_id.as_deref()),
            references,
            subject,
            to: mail.recipients.to,
        });

        Ok((account, composed))
    }

    /// Whether a message with this Message-ID reached the account's sent mail, for one whose
    /// outcome is not known. An account that keeps no sent mail has none.
    pub async fn has_sent(
        &self,
        account_id: &AccountId,
        rfc_message_id: &str,
    ) -> Result<bool, EngineError> {
        let account = self.engine.require_account(account_id).await?;
        let ids = parse_message_ids(Some(rfc_message_id));
        // Gmail's own search finds a message at once, wherever it is filed.
        let (role, search) = match (ids.first(), account.provider) {
            (None, _) => return Ok(false),
            (Some(id), AccountProvider::Gmail) => (
                MailboxRole::All,
                MailboxSearch::GmailRaw {
                    query: format!("rfc822msgid:{id}"),
                },
            ),
            (Some(id), _) => (MailboxRole::Sent, by_message_id(id)),
        };
        let Some(path) = self.mailbox(account_id, role).await? else {
            return Ok(false);
        };

        self.engine
            .run_account_work(account_id, |engine| async move {
                let mut session = engine.foreground_session(&account).await?;
                let found = session.scope().session.has_message(&path, &search).await;

                Ok(session.finish(found).await?)
            })
            .await
    }

    /// Sends over SMTP, then sees to the copy in Sent, and answers the recipients the server refused
    /// while it took the message for others.
    ///
    /// Once the server has the message nothing can make this fail: a missing copy costs less than the
    /// user sending twice. `permit` is asked right before the server gets it. An error means that it is certainly not sent, except for
    /// [`MailError::SendUnknown`] and [`EngineError::Unforeseen`].
    pub async fn hand_over(
        &self,
        written: WrittenMail,
        permit: HandOverPermit,
    ) -> Result<Vec<String>, EngineError> {
        let WrittenMail {
            account,
            auth,
            composed,
        } = written;
        let is_renewable = matches!(auth, ImapAuth::OAuth { .. });

        match self.try_once(&account, &composed, auth, &permit).await {
            // An access token can stop working before its time. A refused sign-in means that
            // nothing was handed over, so this cannot send twice.
            Err(EngineError::Mail(MailError::Auth { .. })) if is_renewable => {
                let renewed = self.sign_ins.resolve(&account).await?;

                self.try_once(&account, &composed, renewed, &permit).await
            }
            answer => answer,
        }
    }

    async fn try_once(
        &self,
        account: &MailAccount,
        composed: &Arc<ComposedMessage>,
        auth: ImapAuth,
        permit: &HandOverPermit,
    ) -> Result<Vec<String>, EngineError> {
        let (sender, account, composed) = (self.clone(), account.clone(), Arc::clone(composed));
        let account_id = account.account_id.clone();
        let request = SmtpSendRequest {
            account_id: account_id.clone(),
            auth: auth.clone(),
            envelope: composed.envelope.clone(),
            message: Arc::clone(&composed.transmitted),
            permit: Arc::clone(permit),
            server: account.smtp.clone(),
        };

        self.engine
            .finish_account_work(&account_id, |engine| async move {
                let answer = sender.smtp.send(request).await;

                if let Err(MailError::Auth { .. }) = answer {
                    sender.sign_ins.refused(&account.account_id, &auth).await;
                }

                let sent = answer?;

                // In a task of its own, so that not even a panic there can call the send failed.
                let filing = {
                    let (sender, account) = (sender.clone(), account.clone());
                    tokio::spawn(async move { sender.file_sent_copy(&account, &composed).await })
                };

                if !matches!(filing.await, Ok(Ok(()))) {
                    tracing::warn!("message sent, but its Sent copy was not filed");
                }

                engine.request_sync(Some(&account.account_id), SyncSource::Automatic);

                Ok(sent.refused)
            })
            .await
    }

    async fn file_sent_copy(
        &self,
        account: &MailAccount,
        composed: &ComposedMessage,
    ) -> Result<(), EngineError> {
        let filer = sent_copy_filer(account.provider);

        if matches!(filer, SentCopyFiler::Server) {
            return Ok(());
        }

        let Some(path) = self.mailbox(&account.account_id, MailboxRole::Sent).await? else {
            tracing::warn!("message sent, but the account has no Sent folder to keep a copy in");

            return Ok(());
        };

        if matches!(filer, SentCopyFiler::Kisa) {
            return update_sent(&self.engine, account, &path, Some(composed)).await;
        }

        let account = account.clone();
        // Apart from the send, so that the user does not wait for it.
        self.engine
            .start_account_work(&account.account_id.clone(), |engine| async move {
                let sent_at = tokio::time::Instant::now();

                for after in LATE_COPY_AFTER {
                    tokio::time::sleep_until(sent_at + after).await;
                    // The next sync shows it if this cannot.
                    let _ = update_sent(&engine, &account, &path, None).await;
                }
            });

        Ok(())
    }

    /// The account's address, with the name it signs mail with.
    async fn sender_of(&self, account: &MailAccount) -> Result<OutgoingAddress, EngineError> {
        let account_id = account.account_id.clone();
        let name = self
            .db
            .read("Could not load the account", move |connection| {
                connection
                    .prepare_cached("SELECT display_name FROM mail_accounts WHERE account_id = ?1")?
                    .query_row(params![account_id.as_str()], |row| {
                        row.get::<_, Option<String>>(0)
                    })
                    .optional()
            })
            .await?;

        Ok(OutgoingAddress {
            address: account.email.clone(),
            name: name.flatten(),
        })
    }

    async fn mailbox(
        &self,
        account_id: &AccountId,
        role: MailboxRole,
    ) -> Result<Option<String>, EngineError> {
        let mailboxes = self.engine.store().get_mailboxes(account_id).await?;

        Ok(mailboxes
            .into_iter()
            .find(|mailbox| mailbox.selectable && mailbox.role == role)
            .map(|mailbox| mailbox.path))
    }

    /// The conversation a message is in by now: where providers have none of their own, a message that
    /// joins two makes them one.
    async fn thread_of(
        &self,
        account_id: &AccountId,
        message_id: &MessageId,
    ) -> Result<Option<ThreadKey>, StoreError> {
        let ids = (account_id.clone(), message_id.clone());
        let thread_id = self
            .db
            .read("Could not load the conversation", move |connection| {
                connection
                    .prepare_cached(
                        "SELECT thread_id FROM mail_messages
                         WHERE account_id = ?1 AND message_id = ?2",
                    )?
                    .query_row(params![ids.0.as_str(), ids.1.as_str()], |row| {
                        row.get(0).map(|Id(thread_id)| thread_id)
                    })
                    .optional()
            })
            .await?;

        Ok(thread_id.map(|thread_id| ThreadKey {
            account_id: account_id.clone(),
            thread_id,
        }))
    }

    /// The conversation with the text a reply quotes, as far as that can be had: offline, a reply
    /// quotes what is cached.
    async fn conversation(&self, key: &ThreadKey) -> Result<Conversation, EngineError> {
        let conversation = read_conversation(&self.db, key)
            .await?
            .ok_or(EngineError::ConversationGone)?;

        if !conversation.missing_bodies || self.engine.ensure_thread_bodies(key).await.is_err() {
            return Ok(conversation);
        }

        Ok(read_conversation(&self.db, key)
            .await?
            .unwrap_or(conversation))
    }

    /// The ids that thread a reply under the message it answers: that message's own, and all that
    /// are known of those before it.
    async fn threading(
        &self,
        account_id: &AccountId,
        parent: &ThreadMessage,
    ) -> Result<(Option<String>, Vec<String>), StoreError> {
        let key = (account_id.clone(), parent.id.clone());
        let ids = self
            .db
            .read("Could not load the conversation", move |connection| {
                connection
                    .prepare_cached(
                        "SELECT first_reference, in_reply_to, rfc822_message_id FROM mail_messages
                         WHERE account_id = ?1 AND message_id = ?2",
                    )?
                    .query_row(params![key.0.as_str(), key.1.as_str()], |row| {
                        Ok([row.get(0)?, row.get(1)?, row.get(2)?])
                    })
                    .optional()
            })
            .await?;
        let ids: [Option<String>; 3] = ids.unwrap_or_default();

        Ok((ids[2].clone(), ids.into_iter().flatten().collect()))
    }

    /// The files of a message being forwarded, from the server.
    async fn original_attachments(
        &self,
        account: &MailAccount,
        message_id: &MessageId,
        listed: &[StoredMailAttachment],
    ) -> Result<Vec<OutgoingAttachment>, EngineError> {
        let wanted: Vec<StoredMailAttachment> = listed
            .iter()
            .filter(|part| {
                !part.filename.is_empty()
                    || part.disposition.as_deref() == Some("attachment")
                    || part.content_id.is_some()
            })
            .cloned()
            .collect();

        if wanted.is_empty() {
            return Ok(Vec::new());
        }

        let (account, message_id) = (account.clone(), message_id.clone());

        self.engine
            .run_account_work(&account.account_id.clone(), |engine| async move {
                let mut session = engine.foreground_session(&account).await?;
                let fetched = fetch_all(&mut session, &message_id, wanted).await;

                if let Err(MailError::MailboxMissing { .. }) = fetched {
                    // Refused each time until a sync has read the rebuilt mailbox.
                    engine.request_sync(Some(&account.account_id), SyncSource::Automatic);
                }

                Ok(session.finish(fetched).await?)
            })
            .await
    }
}

/// The Message-ID a message was given, without angle brackets, or a new one.
fn message_id_for(account: &MailAccount, given: Option<&str>) -> String {
    parse_message_ids(given)
        .first()
        .map_or_else(|| new_message_id(&account.email), |id| (*id).to_owned())
}

async fn fetch_all(
    session: &mut AccountSession,
    message_id: &MessageId,
    parts: Vec<StoredMailAttachment>,
) -> Result<Vec<OutgoingAttachment>, MailError> {
    let mut attachments = Vec::with_capacity(parts.len());

    for part in parts {
        if let Some(fetched) =
            fetch_attachment(&mut session.scope(), message_id, &part.section).await?
        {
            attachments.push(OutgoingAttachment {
                bytes: fetched.bytes.into(),
                content_id: part.content_id,
                filename: fetched.filename,
                media_type: fetched.media_type,
            });
        }
    }

    Ok(attachments)
}

fn by_message_id(id: &str) -> MailboxSearch {
    MailboxSearch::Header {
        name: "Message-ID".to_owned(),
        value: format!("<{id}>"),
    }
}

/// Reads Sent again and shows what is new, after adding a copy of a message if one is given and
/// Sent does not have it, so that a retry never leaves two.
async fn update_sent(
    engine: &Engine,
    account: &MailAccount,
    path: &str,
    missing: Option<&ComposedMessage>,
) -> Result<(), EngineError> {
    let mut session = engine.foreground_session(account).await?;
    let updated = {
        let _turn = engine.cache_turn(&account.account_id).await;

        add_and_read(&mut session, path, missing).await
    };
    let changes = session.finish(updated).await?;
    engine
        .publish_changes(&account.account_id, &changes, &[])
        .await?;

    Ok(())
}

async fn add_and_read(
    session: &mut AccountSession,
    path: &str,
    missing: Option<&ComposedMessage>,
) -> Result<ThreadChanges, MailError> {
    let mut scope = session.scope();

    if let Some(message) = missing
        && !scope
            .session
            .has_message(path, &by_message_id(&message.message_id))
            .await?
    {
        scope
            .session
            .append(path, &message.sent_copy(), &["\\Seen".to_owned()])
            .await?;
    }

    refresh_mailboxes(&mut scope, &[path]).await
}

/// The worker's way to the servers.
pub struct ScheduledSender {
    is_online: Box<dyn Fn() -> bool + Send + Sync>,
    sender: MailSender,
}

impl ScheduledSender {
    pub fn new(sender: MailSender, is_online: impl Fn() -> bool + Send + Sync + 'static) -> Self {
        Self {
            is_online: Box::new(is_online),
            sender,
        }
    }
}

impl ScheduledDelivery for ScheduledSender {
    fn is_online(&self) -> bool {
        (self.is_online)()
    }

    fn write(&self, mail: OutgoingMail) -> Fut<'_, Result<HandOver<'_>, NotSent>> {
        Box::pin(async move {
            let written = self.sender.write(mail).await.map_err(|error| NotSent {
                failure: writing_failure(&error),
                message: error.to_user_error(fallback::SEND_MESSAGE),
            })?;

            let hand_over: HandOver<'_> = Box::new(move |permit| {
                Box::pin(async move {
                    self.sender
                        .hand_over(written, permit)
                        .await
                        .map_err(|error| NotSent {
                            failure: delivery_failure(&error),
                            message: error.to_user_error(fallback::SEND_MESSAGE),
                        })
                })
            });

            Ok(hand_over)
        })
    }

    fn find_sent<'a>(
        &'a self,
        account_id: &'a AccountId,
        rfc_message_id: &'a str,
    ) -> Fut<'a, SentLookup> {
        Box::pin(async move {
            match self.sender.has_sent(account_id, rfc_message_id).await {
                Ok(true) => SentLookup::Found,
                // Waiting will not let an account that is turned away or gone be looked through.
                // The outcome stays unknown, and the user is asked.
                Ok(false)
                | Err(EngineError::NotConnected | EngineError::Mail(MailError::Auth { .. })) => {
                    SentLookup::Missing
                }
                Err(EngineError::Mail(MailError::Throttled { retry_after, .. })) => {
                    SentLookup::Later { retry_after }
                }
                Err(_) => SentLookup::Later { retry_after: None },
            }
        })
    }
}

/// What it means that a message could not be written out: nothing was handed over, so it can always be
/// tried again.
fn writing_failure(error: &EngineError) -> DeliveryFailure {
    match (error, delivery_failure(error)) {
        (EngineError::ConversationGone, _) => {
            DeliveryFailure::Refused(AttentionReason::MessageInvalid)
        }
        (_, DeliveryFailure::Unknown) => DeliveryFailure::Deferred { retry_after: None },
        (_, failure) => failure,
    }
}

/// What a failed send means for a message. Whatever does not say for certain that
/// nothing was sent counts as unknown.
fn delivery_failure(error: &EngineError) -> DeliveryFailure {
    match error {
        EngineError::Mail(error) => match error {
            MailError::Auth { .. } => {
                DeliveryFailure::Refused(AttentionReason::AccountActionRequired)
            }
            MailError::SendRejected { .. } => {
                DeliveryFailure::Refused(AttentionReason::DeliveryRejected)
            }
            MailError::Protocol { .. } => DeliveryFailure::Refused(AttentionReason::MessageInvalid),
            MailError::Throttled { retry_after, .. } => DeliveryFailure::Deferred {
                retry_after: *retry_after,
            },
            // The store is only read before the message is handed over.
            MailError::Connection { .. } | MailError::Store { .. } => {
                DeliveryFailure::Deferred { retry_after: None }
            }
            MailError::SendUnknown { .. }
            | MailError::MailboxMissing { .. }
            | MailError::Hidden { .. } => DeliveryFailure::Unknown,
        },
        EngineError::NotConnected => {
            DeliveryFailure::Refused(AttentionReason::AccountActionRequired)
        }
        // Said only of work that did not begin.
        EngineError::Disconnecting => DeliveryFailure::Deferred { retry_after: None },
        _ => DeliveryFailure::Unknown,
    }
}
