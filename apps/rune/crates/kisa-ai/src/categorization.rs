//! Choosing labels for a conversation. Kisa only ever adds labels the user already has.

use std::collections::HashSet;
use std::sync::Arc;

use kisa_contracts::{Label, LabelId, LabelKind, Reply, ThreadKey, UserError};
use kisa_text::collate::locale_compare;
use tokio::sync::Semaphore;

use crate::context::load_context;
use crate::generation::{CategorizationAnswer, choose_model, generate};
use crate::host::AiHost;
use crate::prompts::{CATEGORIZATION_SYSTEM, CatalogLabel, categorization_prompt};
use crate::providers::Providers;

const MAX_LABELS: usize = 3;

pub(crate) struct Categorizer {
    host: Arc<dyn AiHost>,
    providers: Arc<Providers>,
    /// One at a time, whether the user asked or new mail arrived.
    turn: Semaphore,
}

impl Categorizer {
    pub fn new(host: Arc<dyn AiHost>, providers: Arc<Providers>) -> Self {
        Self {
            host,
            providers,
            turn: Semaphore::new(1),
        }
    }

    /// Answers the labels it added.
    pub async fn categorize(&self, key: &ThreadKey) -> Reply<Vec<LabelId>> {
        let chosen = self.choose(key).await?;
        self.apply(key, chosen).await
    }

    /// For a new conversation, if the user turned this on for the account. Asked again before
    /// anything is changed, since choosing takes a while.
    pub async fn categorize_new(&self, key: &ThreadKey) -> Reply<()> {
        if !self.host.categorizes_new_mail(&key.account_id).await? {
            return Ok(());
        }
        let chosen = self.choose(key).await?;

        if !chosen.is_empty() && self.host.categorizes_new_mail(&key.account_id).await? {
            self.apply(key, chosen).await?;
        }
        Ok(())
    }

    async fn choose(&self, key: &ThreadKey) -> Reply<Vec<LabelId>> {
        let mut labels = self.host.labels(&key.account_id).await?;
        labels.retain(|label| label.kind == LabelKind::User);
        labels.sort_by(|left, right| {
            locale_compare(&left.name, &right.name)
                .then_with(|| locale_compare(left.id.as_str(), right.id.as_str()))
        });

        if labels.is_empty() {
            return Ok(Vec::new());
        }

        // New mail may not have its bodies yet, and the model reads them.
        self.host.fetch_bodies(key).await;

        let (settings, thread, current) = tokio::try_join!(
            self.host.settings(),
            load_context(self.host.as_ref(), key),
            self.current_labels(key)
        )?;
        let model = choose_model(&settings, None)?;

        let mut current: Vec<&str> = labels
            .iter()
            .filter(|label| current.contains(&label.id))
            .map(|label| label.id.as_str())
            .collect();
        current.sort_unstable();
        let catalog: Vec<CatalogLabel<'_>> = labels
            .iter()
            .map(|label| CatalogLabel {
                id: label.id.as_str(),
                name: &label.name,
            })
            .collect();
        let prompt = categorization_prompt(&thread, &current, &catalog);

        let _turn = self
            .turn
            .acquire()
            .await
            .map_err(|_| kisa_contracts::fallback::CATEGORIZE_THREAD)?;
        let answer: CategorizationAnswer =
            generate(&self.providers, &model, CATEGORIZATION_SYSTEM, &prompt).await?;

        check_labels(&answer.label_ids, &labels)
    }

    async fn apply(&self, key: &ThreadKey, chosen: Vec<LabelId>) -> Reply<Vec<LabelId>> {
        if chosen.is_empty() {
            return Ok(chosen);
        }
        let current = self.current_labels(key).await?;
        let missing: Vec<LabelId> = chosen
            .into_iter()
            .filter(|label_id| !current.contains(label_id))
            .collect();

        for label_id in &missing {
            self.host.add_label(key, label_id).await?;
        }
        Ok(missing)
    }

    async fn current_labels(&self, key: &ThreadKey) -> Reply<HashSet<LabelId>> {
        self.host
            .thread_labels(key)
            .await
            .map_err(|_| "Could not load the conversation's labels".into())
    }
}

/// The model read hostile text, so its answer is taken whole or not at all.
fn check_labels(answer: &[String], available: &[Label]) -> Reply<Vec<LabelId>> {
    let refuse = |problem: &str| {
        UserError::new(format!(
            "The AI categorization response contained {problem}"
        ))
    };

    if answer.len() > MAX_LABELS {
        return Err(refuse("more than three label ids"));
    }
    if answer.iter().any(String::is_empty) {
        return Err(refuse("an empty label id"));
    }
    if answer.iter().collect::<HashSet<_>>().len() != answer.len() {
        return Err(refuse("duplicate label ids"));
    }

    answer
        .iter()
        .map(|chosen| {
            available
                .iter()
                .find(|label| label.id == chosen.as_str())
                .map(|label| label.id.clone())
                .ok_or_else(|| refuse("an unknown label id"))
        })
        .collect()
}
