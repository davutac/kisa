//! How far mail indexing has come, from 0 to 1. The total is the server's estimate, so work past it
//! counts as done.

use kisa_contracts::IndexProgress;

/// `None` while the mailbox's size is not known.
pub fn index_ratio(progress: &IndexProgress) -> Option<f64> {
    let estimate = estimate(progress)?;

    Some((progress.indexed_messages as f64 / estimate as f64).min(1.0))
}

/// Several mailboxes together, weighted by their messages; `None` until every size is known.
pub fn overall_index_ratio<'a>(
    accounts: impl IntoIterator<Item = &'a IndexProgress>,
) -> Option<f64> {
    let (mut estimated, mut indexed) = (0, 0);

    for progress in accounts {
        let estimate = estimate(progress)?;
        estimated += estimate;
        indexed += progress.indexed_messages.min(estimate);
    }

    (estimated > 0).then(|| indexed as f64 / estimated as f64)
}

fn estimate(progress: &IndexProgress) -> Option<u64> {
    progress.estimated_messages.filter(|estimate| *estimate > 0)
}
