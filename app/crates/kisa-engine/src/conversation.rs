//! Opening a conversation and its attachments, and copying its code.

use futures::StreamExt;
use kisa_contracts::{
    MailThread, MessageId, SenderBrand, ThreadId, ThreadKey, ThreadLoadRequest, ThreadMessage,
};
use kisa_db::StoreError;
use kisa_mail::MailError;
use kisa_mail::attachments::{FetchedAttachment, fetch_attachment};
use kisa_mail::ids::AccountId;
use kisa_mail::mutations::ThreadAction;
use kisa_mail::store::{MailAccount, ThreadChanges};
use kisa_mail::sync::load_thread_bodies;
use kisa_shared::sender_trust::can_apply_sender_trust;
use kisa_store::mail_changes::{NewChange, read_state_to_come};
use kisa_store::reads::{Conversation, MessageSource, read_conversation, read_thread_code};
use kisa_store::trusted_senders::load_trusted_image_senders;
use tokio::sync::oneshot;
use zeroize::Zeroizing;

use crate::Engine;
use crate::account::AccountSession;
use crate::error::EngineError;
use crate::ports::BrandQuery;
use crate::worker::SyncSource;

const BRAND_CONCURRENCY: usize = 3;

/// Which of the senders' logos a conversation gets.
#[derive(Clone, Copy, PartialEq)]
enum Logos {
    /// Those kept from before.
    Kept,
    /// Also those of trusted senders that have to be fetched.
    LookedUp,
}

impl Engine {
    /// A conversation from the cache, after downloading any text the background has not reached.
    /// Offline, what is cached is given. Opening an unread conversation marks it read.
    ///
    /// A `cached_only` load asks the server for no inline images and leaves the conversation unread,
    /// and says in `awaits_server` whether they are owed: the UI
    /// shows the conversation at once and loads it in full after.
    pub async fn load_thread(&self, request: ThreadLoadRequest) -> Result<MailThread, EngineError> {
        let account_id = request.key.account_id.clone();

        self.run_account_work(&account_id, |engine| async move {
            engine.open_thread(&request.key, request.cached_only).await
        })
        .await
    }

    /// A conversation the user may be about to open, if the cache holds its text. Nothing may come of
    /// it, so no server hears of it, neither the account's nor the sender's, and it stays unread.
    pub async fn peek_thread(&self, key: ThreadKey) -> Result<Option<MailThread>, EngineError> {
        self.run_account_work(&key.account_id.clone(), |engine| async move {
            let found = read_conversation(engine.db(), &key).await?;
            let Some(conversation) = found.filter(|found| !found.missing_bodies) else {
                return Ok(None);
            };
            let account = engine.require_account(&key.account_id).await?;

            engine
                .show_from_cache(&account, conversation, Logos::Kept)
                .await
                .map(Some)
        })
        .await
    }

    /// What is shown of a conversation before its server is asked for anything.
    async fn show_from_cache(
        &self,
        account: &MailAccount,
        conversation: Conversation,
        logos: Logos,
    ) -> Result<MailThread, EngineError> {
        let Conversation {
            mut thread,
            sources,
            is_unread,
            ..
        } = conversation;

        self.add_sender_brands(&account.account_id, &sources, &mut thread.messages, logos)
            .await;
        let missing_images = self
            .show_inline_images(account, &sources, &mut thread.messages, false)
            .await?;
        let key = ThreadKey {
            account_id: thread.account_id.clone(),
            thread_id: thread.thread_id.clone(),
        };
        thread.awaits_server = missing_images > 0 || self.is_unread(&key, is_unread).await?;

        Ok(thread)
    }

    async fn open_thread(
        &self,
        key: &ThreadKey,
        cached_only: bool,
    ) -> Result<MailThread, EngineError> {
        let conversation = read_conversation(self.db(), key)
            .await?
            .ok_or(EngineError::ConversationGone)?;
        let account = self.require_account(&key.account_id).await?;

        let conversation = if conversation.missing_bodies {
            self.with_missing_bodies(&account, conversation).await?
        } else {
            conversation
        };

        if cached_only {
            return self
                .show_from_cache(&account, conversation, Logos::LookedUp)
                .await;
        }

        let Conversation {
            mut thread,
            sources,
            is_unread,
            ..
        } = conversation;

        self.add_sender_brands(
            &account.account_id,
            &sources,
            &mut thread.messages,
            Logos::LookedUp,
        )
        .await;
        self.show_inline_images(&account, &sources, &mut thread.messages, true)
            .await?;

        // Only saved, so that reading waits for no server.
        if self.is_unread(key, is_unread).await?
            && self
                .save_unasked(
                    key,
                    NewChange {
                        action: ThreadAction::SetRead { read: true },
                        is_quiet: true,
                        is_undo: false,
                    },
                )
                .await
                .is_err()
        {
            tracing::warn!("Could not mark a conversation read");
        }

        thread.awaits_server = false;

        Ok(thread)
    }

    /// The conversation once its missing text is downloaded, as far as that works.
    async fn with_missing_bodies(
        &self,
        account: &MailAccount,
        conversation: Conversation,
    ) -> Result<Conversation, EngineError> {
        let key = ThreadKey {
            account_id: conversation.thread.account_id.clone(),
            thread_id: conversation.thread.thread_id.clone(),
        };
        let changes = self
            .fetch_bodies_of(account, &key.thread_id)
            .await
            .unwrap_or_default();
        self.publish_changes(&key.account_id, &changes, &[]).await?;

        Ok(read_conversation(self.db(), &key)
            .await?
            .unwrap_or(conversation))
    }

    /// Downloads the text of a conversation that the background has not reached.
    pub async fn ensure_thread_bodies(&self, key: &ThreadKey) -> Result<(), EngineError> {
        let key = key.clone();

        self.run_account_work(&key.account_id.clone(), |engine| async move {
            let account = engine.require_account(&key.account_id).await?;
            let changes = engine.fetch_bodies_of(&account, &key.thread_id).await?;
            engine
                .publish_changes(&key.account_id, &changes, &[])
                .await?;

            Ok(())
        })
        .await
    }

    async fn fetch_bodies_of(
        &self,
        account: &MailAccount,
        thread_id: &ThreadId,
    ) -> Result<ThreadChanges, MailError> {
        let mut session = self.foreground_session(account).await?;
        let loaded = load_thread_bodies(&mut session.scope(), thread_id).await;

        self.finish_read(session, account, loaded).await
    }

    /// One attachment's bytes, downloaded when the user asks for them.
    pub async fn load_attachment(
        &self,
        account_id: &AccountId,
        message_id: MessageId,
        section: String,
    ) -> Result<FetchedAttachment, EngineError> {
        let id = account_id.clone();

        self.run_account_work(account_id, |engine| async move {
            let account = engine.require_account(&id).await?;
            let mut session = engine.foreground_session(&account).await?;
            let fetched = fetch_attachment(&mut session.scope(), &message_id, &section).await;

            engine
                .finish_read(session, &account, fetched)
                .await?
                .ok_or_else(|| {
                    EngineError::Mail(MailError::Protocol {
                        account_id: id,
                        message: "The attachment is no longer on the server".to_owned(),
                    })
                })
        })
        .await
    }

    /// Ends a read of cached mail by its UID. One refused because the mailbox was rebuilt since it
    /// was cached asks for a sync: only a pass starts that mailbox over, and until one has, the
    /// same read is refused each time.
    async fn finish_read<T>(
        &self,
        session: AccountSession,
        account: &MailAccount,
        ended: Result<T, MailError>,
    ) -> Result<T, MailError> {
        if let Err(MailError::MailboxMissing { .. }) = ended {
            self.request_sync(Some(&account.account_id), SyncSource::Automatic);
        }

        session.finish(ended).await
    }

    /// Whether the conversation is unread once every change under way is made.
    async fn is_unread(&self, key: &ThreadKey, is_cached_unread: bool) -> Result<bool, StoreError> {
        let to_come = read_state_to_come(self.db(), key).await?;

        Ok(to_come.map_or(is_cached_unread, |read| !read))
    }

    /// Looking up a logo that is not kept contacts the sender's servers, so it needs the consent
    /// that remote images need.
    async fn add_sender_brands(
        &self,
        account_id: &AccountId,
        sources: &[MessageSource],
        messages: &mut [ThreadMessage],
        logos: Logos,
    ) {
        let trusted = load_trusted_image_senders(self.db(), account_id).await.ok();
        let lookups: Vec<_> = sources
            .iter()
            .zip(messages.iter())
            .map(|(source, message)| {
                self.0.options.brands.find(BrandQuery {
                    allow_discovery: logos == Logos::LookedUp
                        && can_apply_sender_trust(message)
                        && trusted
                            .as_ref()
                            .is_some_and(|trusted| trusted.contains(&source.from_address)),
                    from_address: &source.from_address,
                    headers: &source.headers,
                })
            })
            .collect();
        let brands: Vec<Option<SenderBrand>> = futures::stream::iter(lookups)
            .buffered(BRAND_CONCURRENCY)
            .collect()
            .await;

        for (message, brand) in messages.iter_mut().zip(brands) {
            message.sender_brand = brand;
        }
    }

    /// Puts the conversation's latest code on the clipboard. The code itself is never answered.
    pub async fn copy_one_time_code(&self, key: &ThreadKey) -> Result<(), EngineError> {
        let key = key.clone();

        self.run_account_work(&key.account_id.clone(), |engine| async move {
            let code = read_thread_code(engine.db(), &key)
                .await?
                .ok_or(EngineError::CodeUnavailable)?;
            let (done, copied) = oneshot::channel();
            engine.0.options.shell.copy_text(
                Zeroizing::new(code.expose().to_owned()),
                Box::new(move |reply| {
                    let _ = done.send(reply.is_ok());
                }),
            );

            match copied.await {
                Ok(true) => Ok(()),
                _ => Err(EngineError::CodeNotCopied),
            }
        })
        .await
    }
}
