//! What the UI reads from the cache. No server is asked: search too covers what is cached.

use kisa_contracts::{
    KisaEvent, SearchRequest, SearchResults, SenderSuggestion, SenderSuggestionRequest, ThreadPage,
    ThreadPageRequest, TrustedImageSender, UnreadCounts, UnreadLabels,
};
use kisa_mail::ids::AccountId;
use kisa_store::reads::{read_thread_page, read_unread_counts, read_unread_labels};
use kisa_store::search::search_threads;
use kisa_store::trusted_senders::{list_trusted_image_senders, trust_image_sender};

use crate::Engine;
use crate::error::EngineError;

impl Engine {
    pub async fn thread_page(&self, request: ThreadPageRequest) -> Result<ThreadPage, EngineError> {
        Ok(read_thread_page(self.db(), request).await?)
    }

    pub async fn search(&self, request: SearchRequest) -> Result<SearchResults, EngineError> {
        Ok(search_threads(self.db(), request, self.now()).await?)
    }

    pub async fn suggest_senders(
        &self,
        request: SenderSuggestionRequest,
    ) -> Result<Vec<SenderSuggestion>, EngineError> {
        Ok(self.0.correspondents.suggest(self.db(), request).await?)
    }

    /// Reads the people each account writes with, so that the first completion while composing need
    /// not wait. It scans the whole index: call it once the first page is shown.
    pub async fn warm_correspondents(&self) {
        if self.0.correspondents.warm(self.db()).await.is_err() {
            tracing::warn!("people to write to are read when they are first asked for");
        }
    }

    pub async fn unread_counts(
        &self,
        account_ids: &[AccountId],
    ) -> Result<UnreadCounts, EngineError> {
        Ok(read_unread_counts(self.db(), account_ids).await?)
    }

    pub async fn unread_labels(
        &self,
        account_ids: &[AccountId],
    ) -> Result<UnreadLabels, EngineError> {
        Ok(read_unread_labels(self.db(), account_ids).await?)
    }

    pub async fn trusted_image_senders(&self) -> Result<Vec<TrustedImageSender>, EngineError> {
        Ok(list_trusted_image_senders(self.db()).await?)
    }

    /// Always shows this sender's remote images, for this account only. Answers every account's
    /// trusted senders, which every window is told of too.
    pub async fn trust_image_sender(
        &self,
        sender: &TrustedImageSender,
    ) -> Result<Vec<TrustedImageSender>, EngineError> {
        let senders = trust_image_sender(self.db(), sender).await?;
        self.send(KisaEvent::TrustedImageSendersChanged(Ok(senders.clone())));

        Ok(senders)
    }
}
