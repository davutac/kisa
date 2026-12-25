//! What syncs now and how far the search index is. Nothing here moves by itself: scenarios and
//! tests set it.

use kisa_contracts::{AccountId, IndexProgress, IndexStatus, KisaEvent, Reply, WaitingChange};

use super::FakeWorld;

impl FakeWorld {
    /// The progress of an account whose whole mailbox is indexed.
    pub fn complete_progress(&self, account_id: &AccountId) -> IndexProgress {
        let mail = || {
            self.messages
                .iter()
                .filter(|message| message.account_id == *account_id)
        };
        let messages = mail().count() as u64;
        let threads = self.conversations(std::slice::from_ref(account_id)).len() as u64;

        IndexProgress {
            account_id: account_id.clone(),
            error: None,
            estimated_messages: Some(messages),
            estimated_threads: Some(threads),
            indexed_messages: messages,
            indexed_threads: threads,
            oldest_indexed_at: mail().map(|message| message.sent_at).min(),
            status: IndexStatus::Complete,
        }
    }

    pub fn set_progress(&mut self, progress: IndexProgress) {
        let known = self
            .progress
            .iter_mut()
            .find(|known| known.account_id == progress.account_id);

        match known {
            Some(known) => *known = progress,
            None => self.progress.push(progress),
        }

        self.emit(KisaEvent::IndexProgressChanged(self.progress.clone()));
    }

    /// Changes the status of one account, or of all.
    pub fn set_index_status(&mut self, account_id: Option<&AccountId>, status: IndexStatus) {
        for progress in &mut self.progress {
            if account_id.is_none_or(|id| *id == progress.account_id) {
                progress.status = status;
            }
        }

        self.emit(KisaEvent::IndexProgressChanged(self.progress.clone()));
    }

    /// Changes left from an earlier run, which the lists show as done.
    pub fn set_waiting_changes(&mut self, account_id: AccountId, changes: Vec<WaitingChange>) {
        self.emit(KisaEvent::MailChangesWaiting {
            account_id,
            changes,
        });
    }

    pub fn set_syncing(&mut self, accounts: Vec<AccountId>) {
        self.syncing.clone_from(&accounts);
        self.emit(KisaEvent::SyncStatusChanged {
            account_ids: accounts,
        });
    }

    /// Checks for mail and finds none.
    pub fn reindex(&mut self, account_id: &AccountId) -> Reply<()> {
        self.require_account(account_id)?;
        let before = self.syncing.clone();
        let mut during = before.clone();

        if !during.contains(account_id) {
            during.push(account_id.clone());
        }

        self.set_syncing(during);
        self.set_syncing(before);

        Ok(())
    }
}
