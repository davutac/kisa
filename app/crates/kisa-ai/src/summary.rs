//! Summarizing a conversation. The model decides what to say and in what form.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use kisa_contracts::{AccountId, AiSummaryLine, AiThreadSummary, Reply, ThreadKey, fallback};
use kisa_shared::ai_instructions::DEFAULT_SUMMARY_INSTRUCTIONS;
use kisa_text::{utf16, whitespace};
use tokio_util::sync::CancellationToken;

use crate::context::load_context;
use crate::generation::{SummaryAnswer, choose_model, generate};
use crate::host::AiHost;
use crate::prompts::{Instructions, SUMMARY_SYSTEM, summary_prompt};
use crate::providers::Providers;
use crate::writing::{or_default, runtime_context};

const NOTHING_SAID: &str = "The AI model gave no summary. Try again";

/// Far more than a summary needs, also one the user wants to be long. They bound what a model that does
/// not stop puts on the screen.
const MAX_LENGTH: usize = 8_000;
const MAX_LINES: usize = 100;

pub(crate) async fn summarize(
    host: &dyn AiHost,
    providers: &Providers,
    key: &ThreadKey,
) -> Reply<AiThreadSummary> {
    let settings = host.settings().await?;
    let model = choose_model(&settings, None)?;
    // The conversation is open, but the text of its latest messages may still be on its way.
    host.fetch_bodies(key).await;
    let thread = load_context(host, key).await?;
    let instructions = Instructions {
        standing: or_default(
            &settings.summary_user_instructions,
            DEFAULT_SUMMARY_INSTRUCTIONS,
        ),
        request: None,
        styles: &[],
    };
    let prompt = summary_prompt(
        key.account_id.as_str(),
        &thread,
        instructions,
        &runtime_context(),
    );
    let answer: SummaryAnswer = generate(providers, &model, SUMMARY_SYSTEM, &prompt).await?;

    let lines = to_lines(&answer.lines.join("\n"));
    if lines.is_empty() {
        return Err(NOTHING_SAID.into());
    }
    Ok(AiThreadSummary {
        is_partial: thread.omitted_earlier_messages || thread.lacks_text,
        lines,
    })
}

fn to_lines(summary: &str) -> Vec<AiSummaryLine> {
    let summary = whitespace::trim(summary);
    let mut short = utf16::prefix(summary, MAX_LENGTH).to_owned();
    if short.len() < summary.len() {
        short.push('…');
    }
    short.lines().filter_map(to_line).take(MAX_LINES).collect()
}

/// `None` for a line with no words. Models like to mark words as bold although they are told not to.
fn to_line(line: &str) -> Option<AiSummaryLine> {
    let line = line.replace("**", "");
    let line = whitespace::trim(&line);
    let is_heading = line.starts_with('#');
    let point = ["- ", "* ", "• "]
        .into_iter()
        .find_map(|mark| line.strip_prefix(mark));
    let words = whitespace::trim(point.unwrap_or(line).trim_start_matches('#'));
    if !words.contains(char::is_alphanumeric) {
        return None;
    }
    // "#4711 has shipped" is no heading.
    let is_heading = is_heading && line.trim_start_matches('#').starts_with(' ');
    Some(match point {
        Some(point) => AiSummaryLine::Point(whitespace::trim(point).to_owned()),
        None if is_heading => AiSummaryLine::Heading(words.to_owned()),
        None => AiSummaryLine::Paragraph(line.to_owned()),
    })
}

/// The accounts whose conversations are being summarized, so that disconnecting one ends it.
#[derive(Default)]
pub(crate) struct Summaries(Mutex<HashMap<AccountId, CancellationToken>>);

impl Summaries {
    /// Drops the work when the account is disconnected, which ends the tool it runs.
    pub async fn unless_disconnected<T>(
        &self,
        account_id: &AccountId,
        work: impl Future<Output = Reply<T>>,
    ) -> Reply<T> {
        let stop = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(account_id.clone())
            .or_default()
            .clone();
        stop.run_until_cancelled(work)
            .await
            .unwrap_or_else(|| Err(fallback::SUMMARIZE_THREAD.into()))
    }

    pub fn stop_account(&self, account_id: &AccountId) {
        let mut accounts = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        // The same account may be connected again, and then starts with a new one.
        if let Some(stop) = accounts.remove(account_id) {
            stop.cancel();
        }
    }
}
