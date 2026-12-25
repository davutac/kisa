//! Builds messages, sends them now or when they are scheduled for, and owns draft attachments.

pub mod attachments;
pub mod drafts;
pub mod mail_send;
pub mod outgoing_message;
pub mod scheduled;
mod signature;

/// Runs blocking file work away from the tasks that serve the UI. A panic there goes on here.
async fn off_thread<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    match tokio::task::spawn_blocking(work).await {
        Ok(answer) => answer,
        Err(error) => match error.try_into_panic() {
            Ok(panic) => std::panic::resume_unwind(panic),
            // Only a runtime that is shutting down cancels it, and it drops this task too.
            Err(_) => std::future::pending().await,
        },
    }
}
