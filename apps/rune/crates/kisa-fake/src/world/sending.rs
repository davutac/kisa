//! Sending: the Undo delay, and what a sent message leaves behind.
//!
//! No mail goes anywhere. A message that "leaves" is filed in Sent, and its draft goes away. It
//! leaves once: a held message is taken out of `held` before anything else happens to it.

use std::time::Duration;

use kisa_contracts::{
    AccountId, AttachmentCapability, CancelOutcome, Done, DraftId, HtmlAndText, LabelId,
    MAX_OUTGOING_ATTACHMENT_BYTES, MessageId, NewMessage, Reply, ReplyAction, SendResult,
    SignatureSnapshot, ThreadId, ThreadKey, ThreadReply, UserError, WindowId, fallback,
};
use kisa_mail::ids::SystemLabel;
use kisa_shared::dates::{Dates, Locale};
use kisa_shared::signature::stitch_signature;
use kisa_text::address::parse_mailbox;

use super::FakeWorld;
use super::attachments::OutgoingFile;
use super::mail::{Attachment, Copy, Letter, Message, Person, format_mailbox};

pub(crate) struct HeldSend {
    account_id: AccountId,
    done: Done<SendResult>,
    draft_id: DraftId,
    failure: Option<UserError>,
    outgoing: Outgoing,
    owner: WindowId,
    /// Tells this send from an earlier one of the same draft that was taken back, whose timer
    /// still runs.
    send_id: String,
}

pub(crate) struct Recipients {
    pub bcc: Vec<String>,
    pub cc: Vec<String>,
    pub to: Vec<String>,
}

/// A message ready to leave.
pub(crate) struct Outgoing {
    pub account_id: AccountId,
    pub attachments: Vec<OutgoingFile>,
    pub body: HtmlAndText,
    pub recipients: Recipients,
    pub about: About,
}

pub(crate) enum About {
    New {
        subject: String,
    },
    Thread {
        action: ReplyAction,
        message_id: MessageId,
        thread_id: ThreadId,
    },
}

/// What a caller asked to send, from either method.
struct Request {
    account_id: AccountId,
    about: About,
    attachments: Vec<AttachmentCapability>,
    body: HtmlAndText,
    draft_id: Option<DraftId>,
    recipients: Recipients,
    signature: Option<SignatureSnapshot>,
}

impl From<NewMessage> for Request {
    fn from(message: NewMessage) -> Self {
        Self {
            about: About::New {
                subject: message.subject,
            },
            account_id: message.account_id,
            attachments: message.attachments,
            body: message.body,
            draft_id: message.draft_id,
            recipients: Recipients {
                bcc: message.bcc,
                cc: message.cc,
                to: message.to,
            },
            signature: message.signature,
        }
    }
}

impl From<ThreadReply> for Request {
    fn from(reply: ThreadReply) -> Self {
        Self {
            about: About::Thread {
                action: reply.action,
                message_id: reply.message_id,
                thread_id: reply.thread_id,
            },
            account_id: reply.account_id,
            attachments: reply.attachments,
            body: reply.body,
            draft_id: reply.draft_id,
            recipients: Recipients {
                bcc: reply.bcc,
                cc: reply.cc,
                to: reply.to,
            },
            signature: reply.signature,
        }
    }
}

impl FakeWorld {
    pub fn send_message(
        &mut self,
        owner: WindowId,
        message: NewMessage,
        failure: Option<UserError>,
        done: Done<SendResult>,
    ) {
        self.send(owner, message.into(), failure, done);
    }

    pub fn send_reply(
        &mut self,
        owner: WindowId,
        reply: ThreadReply,
        failure: Option<UserError>,
        done: Done<SendResult>,
    ) {
        self.send(owner, reply.into(), failure, done);
    }

    /// Sends at once, or after the Undo delay when the message has a draft to go back to.
    /// `failure` is what the mail server answers once the message leaves.
    fn send(
        &mut self,
        owner: WindowId,
        request: Request,
        failure: Option<UserError>,
        done: Done<SendResult>,
    ) {
        let draft_id = request.draft_id.clone();
        let account_id = request.account_id.clone();
        let outgoing = match self.prepare(owner, request) {
            Ok(outgoing) => outgoing,
            Err(error) => return self.answer(done, Err(error)),
        };
        let Some(draft_id) = draft_id else {
            let reply = self.leave(outgoing, failure);
            return self.answer(done, reply);
        };

        if self.is_held(Some(&account_id), &draft_id) {
            self.republish_draft(&account_id, &draft_id);
            return self.answer(done, Err("This message is already being sent".into()));
        }

        let send_id = self.next_id("send");
        self.held.push(HeldSend {
            account_id,
            done,
            draft_id,
            failure,
            outgoing,
            owner,
            send_id: send_id.clone(),
        });
        let delay = self.app.settings.undo_send.seconds();

        if delay == 0 {
            self.send_held(&send_id);
        } else {
            self.later(Duration::from_secs(delay.into()), move |world| {
                world.send_held(&send_id);
            });
        }
    }

    fn prepare(&mut self, owner: WindowId, request: Request) -> Reply<Outgoing> {
        self.enter(owner, fallback::WINDOW_UNKNOWN)?;
        let mut attachments = self.consume_attachments(owner, &request.attachments)?;
        let account_id = request.account_id;

        if request
            .signature
            .as_ref()
            .is_some_and(|signature| signature.account_id != account_id)
        {
            return Err("The signature does not match its account".into());
        }

        self.require_account(&account_id)?;
        attachments.extend(
            request
                .signature
                .as_ref()
                .and_then(|signature| self.signature_image_to_send(&account_id, signature)),
        );

        Ok(Outgoing {
            about: request.about,
            account_id,
            attachments,
            body: stitch_signature(request.body, request.signature.as_ref()),
            recipients: request.recipients,
        })
    }

    pub(super) fn is_held(&self, account_id: Option<&AccountId>, draft_id: &DraftId) -> bool {
        self.find_held(account_id, draft_id).is_some()
    }

    fn find_held(&self, account_id: Option<&AccountId>, draft_id: &DraftId) -> Option<usize> {
        self.held
            .iter()
            .position(|held| Some(&held.account_id) == account_id && held.draft_id == *draft_id)
    }

    /// Drops one held message of an account and returns whom to tell.
    pub(super) fn take_held_of(&mut self, account_id: &AccountId) -> Option<Done<SendResult>> {
        let index = self
            .held
            .iter()
            .position(|held| held.account_id == *account_id)?;

        Some(self.held.remove(index).done)
    }

    /// The delay ended. Does nothing for a message taken back meanwhile.
    fn send_held(&mut self, send_id: &str) {
        let Some(index) = self.held.iter().position(|held| held.send_id == send_id) else {
            return;
        };
        let held = self.held.remove(index);
        let reply = self.leave(held.outgoing, held.failure);

        match reply {
            // A draft left behind would invite sending it twice.
            Ok(_) => self.remove_draft(Some(&held.account_id), &held.draft_id),
            Err(_) => self.republish_draft(&held.account_id, &held.draft_id),
        }

        self.answer(held.done, reply);
    }

    pub fn cancel_send(
        &mut self,
        owner: WindowId,
        account_id: &AccountId,
        draft_id: &DraftId,
    ) -> Reply<CancelOutcome> {
        self.enter(owner, fallback::WINDOW_UNKNOWN)?;

        // A draft that a newer reply replaced cannot be gone back to, so the message goes.
        if self.find_draft(account_id, draft_id).is_none() {
            return Ok(CancelOutcome::TooLate);
        }

        let Some(index) = self.find_held(Some(account_id), draft_id) else {
            return Ok(CancelOutcome::TooLate);
        };

        if self.held[index].owner != owner {
            return Err("Only the window that sent this message can undo it".into());
        }

        let held = self.held.remove(index);
        self.republish_draft(account_id, draft_id);
        self.answer(held.done, Ok(SendResult::Canceled));

        Ok(CancelOutcome::Canceled)
    }

    /// Shows every window the draft again after it was hidden by a send.
    fn republish_draft(&mut self, account_id: &AccountId, draft_id: &DraftId) {
        if let Some(draft) = self.find_draft(account_id, draft_id).cloned() {
            self.announce_draft(&draft);
        }
    }

    // ------------------------------------------------------------ Leaving

    /// Files the message in Sent, in its conversation or a new one.
    pub(super) fn leave(
        &mut self,
        outgoing: Outgoing,
        failure: Option<UserError>,
    ) -> Reply<SendResult> {
        self.require_account(&outgoing.account_id)?;

        if self.is_offline {
            return Err("Could not reach the mail server".into());
        }

        let recipients = Recipients {
            bcc: resolve(&outgoing.recipients.bcc)?,
            cc: resolve(&outgoing.recipients.cc)?,
            to: resolve(&outgoing.recipients.to)?,
        };

        if recipients.to.is_empty() && recipients.cc.is_empty() && recipients.bcc.is_empty() {
            return Err("Add at least one recipient before sending".into());
        }

        let message = self.compose(outgoing, recipients)?;

        if let Some(error) = failure {
            return Err(error);
        }

        self.receive(message);

        Ok(SendResult::Sent {
            refused_recipients: Vec::new(),
        })
    }

    fn compose(&mut self, outgoing: Outgoing, recipients: Recipients) -> Reply<Message> {
        let Outgoing {
            about,
            account_id,
            attachments: files,
            body,
            ..
        } = outgoing;
        let id = self.next_id("sent");
        let mut attachments = Vec::new();
        let (thread_id, subject, html) = match about {
            About::New { subject } => (
                ThreadId::new(format!("{id}-thread")).expect("a counted id"),
                subject,
                body.html,
            ),
            About::Thread {
                action,
                message_id,
                thread_id,
            } => {
                let key = ThreadKey {
                    account_id: account_id.clone(),
                    thread_id,
                };
                let conversation = self
                    .conversation(&key)
                    .ok_or("This conversation is no longer available")?;
                let quoted = conversation
                    .messages()
                    .find(|message| message.id == message_id)
                    .unwrap_or_else(|| conversation.newest());

                if action == ReplyAction::Forward {
                    attachments.clone_from(&quoted.attachments);
                }

                (
                    key.thread_id,
                    with_prefix(action, &quoted.subject),
                    quote(action, &body.html, quoted),
                )
            }
        };

        for file in files {
            let section = (attachments.len() + 2).to_string();
            attachments.push(file.into_attachment(section));
        }

        let size: usize = attachments
            .iter()
            .map(|Attachment { bytes, .. }| bytes.len())
            .sum();

        if size as u64 > MAX_OUTGOING_ATTACHMENT_BYTES {
            return Err("The attachments are too large to send".into());
        }

        let name = self
            .account(&account_id)
            .and_then(|account| account.display_name.clone());
        let sent: LabelId = SystemLabel::Sent.into();

        Ok(Message::new(
            ThreadKey {
                account_id: account_id.clone(),
                thread_id,
            },
            Letter {
                attachments,
                bcc: recipients.bcc,
                cc: recipients.cc,
                copies: vec![Copy::new(vec![sent])],
                from: Person {
                    address: account_id.into(),
                    name,
                },
                html,
                id: MessageId::new(id).expect("a counted id"),
                otp_token: None,
                sent_at: self.now(),
                subject,
                to: recipients.to,
            },
        ))
    }
}

/// Whether a mail server can be given the address as it is, without quoting.
fn is_sendable(address: &str) -> bool {
    let is_plain = |part: &str| {
        !part.is_empty()
            && !part.contains(|character: char| {
                character.is_whitespace() || "\"(),:;<>@[\\]".contains(character)
            })
    };

    address
        .split_once('@')
        .is_some_and(|(local, domain)| is_plain(local) && is_plain(domain))
}

/// The bare addresses of recipients as they were typed.
fn resolve(recipients: &[String]) -> Reply<Vec<String>> {
    recipients
        .iter()
        .map(|recipient| {
            parse_mailbox(recipient)
                .map(|mailbox| mailbox.address)
                .filter(|address| is_sendable(address))
                .ok_or_else(|| UserError::new(format!("Invalid recipient address: {recipient}")))
        })
        .collect()
}

fn with_prefix(action: ReplyAction, subject: &str) -> String {
    let prefix = match action {
        ReplyAction::Forward => "Fwd:",
        ReplyAction::Reply | ReplyAction::ReplyAll => "Re:",
    };

    if subject.to_lowercase().starts_with(&prefix.to_lowercase()) {
        subject.to_owned()
    } else {
        format!("{prefix} {subject}")
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The body followed by the message it answers or passes on, marked up as Gmail does.
fn quote(action: ReplyAction, body: &str, quoted: &Message) -> String {
    let at = Dates::new(Locale::default(), jiff::tz::TimeZone::system()).date_time(quoted.sent_at);
    let from = format_mailbox(&quoted.from);
    let original = &quoted.html;

    if action != ReplyAction::Forward {
        let attribution = escape(&format!("On {at}, {from} wrote:"));

        return format!(
            "{body}<div><br></div><div class=\"gmail_quote\"><div class=\"gmail_attr\">\
             {attribution}<br></div><blockquote class=\"gmail_quote\">{original}</blockquote></div>"
        );
    }

    let mut headers = vec![
        "---------- Forwarded message ---------".to_owned(),
        format!("From: {from}"),
        format!("Date: {at}"),
        format!("Subject: {}", quoted.subject),
    ];

    for (name, addresses) in [("To", &quoted.to), ("Cc", &quoted.cc)] {
        if !addresses.is_empty() {
            headers.push(format!("{name}: {}", addresses.join(", ")));
        }
    }

    let headers: Vec<_> = headers.iter().map(|header| escape(header)).collect();

    format!(
        "{body}<div><br></div><div class=\"gmail_quote\">{}<br><br>{original}</div>",
        headers.join("<br>")
    )
}
