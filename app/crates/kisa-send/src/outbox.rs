//! Sending what a window wrote, with Undo.

use std::sync::Arc;

use kisa_contracts::{
    AccountId, AttachmentCapability, HtmlAndText, NewMessage, Reply, SendResult, SignatureSnapshot,
    ThreadKey, ThreadReply, UndoSendSeconds, UserError, WindowId, fallback,
};

use crate::drafts::Drafts;
use crate::mail_send::{MailSender, NewMail, Recipients, RecipientsError, ReplyMail};
use crate::off_thread;
use crate::outgoing_message::OutgoingAttachment;
use crate::signature::sign;

pub struct Outbox {
    drafts: Arc<Drafts>,
    sender: MailSender,
}

fn refused(error: &RecipientsError) -> UserError {
    UserError::new(error.to_string())
}

impl Outbox {
    pub fn new(drafts: Arc<Drafts>, sender: MailSender) -> Self {
        Self { drafts, sender }
    }

    /// Sends a new message. One that comes from a draft waits out `undo` first.
    pub async fn send(
        &self,
        owner: WindowId,
        message: NewMessage,
        undo: UndoSendSeconds,
    ) -> Reply<SendResult> {
        let recipients = Recipients::parse(&message.to, &message.cc, &message.bcc)
            .map_err(|error| refused(&error))?;
        let account_id = message.account_id;
        let (body, attachments) = self
            .content(
                owner,
                &account_id,
                message.body,
                message.signature.as_ref(),
                message.attachments,
            )
            .await?;
        let mail = NewMail {
            account_id: account_id.clone(),
            attachments,
            body,
            message_id: None,
            recipients,
            subject: message.subject,
        };
        let send = async {
            self.sender
                .send_new(mail)
                .await
                .map_err(|error| error.to_user_error(fallback::SEND_MESSAGE))
        };

        self.drafts
            .send(owner, &account_id, message.draft_id.as_ref(), undo, send)
            .await
    }

    /// Sends a reply or a forward, as [`send`](Self::send) does.
    pub async fn reply(
        &self,
        owner: WindowId,
        reply: ThreadReply,
        undo: UndoSendSeconds,
    ) -> Reply<SendResult> {
        let recipients =
            Recipients::parse(&reply.to, &reply.cc, &reply.bcc).map_err(|error| refused(&error))?;
        let account_id = reply.account_id;
        let (body, attachments) = self
            .content(
                owner,
                &account_id,
                reply.body,
                reply.signature.as_ref(),
                reply.attachments,
            )
            .await?;
        let mail = ReplyMail {
            action: reply.action,
            attachments,
            body,
            message_id: reply.message_id,
            recipients,
            thread: ThreadKey {
                account_id: account_id.clone(),
                thread_id: reply.thread_id,
            },
        };
        let send = async {
            self.sender
                .send_reply(mail)
                .await
                .map_err(|error| error.to_user_error(fallback::SEND_THREAD_MESSAGE))
        };

        self.drafts
            .send(owner, &account_id, reply.draft_id.as_ref(), undo, send)
            .await
    }

    /// The body with its signature, and every file read. Now and not after the wait for Undo: the
    /// window's leave to attach files runs out, and the window may close.
    async fn content(
        &self,
        owner: WindowId,
        account_id: &AccountId,
        body: HtmlAndText,
        signature: Option<&SignatureSnapshot>,
        attachments: Vec<AttachmentCapability>,
    ) -> Reply<(HtmlAndText, Vec<OutgoingAttachment>)> {
        let mut attachments = if attachments.is_empty() {
            Vec::new()
        } else {
            let files = Arc::clone(&self.drafts.attachments);

            off_thread(move || files.consume(owner, &attachments))
                .await
                .map_err(|error| error.into_user_error(fallback::SEND_MESSAGE))?
        };
        let body = sign(
            &self.drafts.db,
            account_id,
            body,
            signature,
            &mut attachments,
        )
        .await
        .map_err(|error| UserError::new(error.to_string()))?;

        Ok((body, attachments))
    }
}
