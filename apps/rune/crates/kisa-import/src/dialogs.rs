use kisa_contracts::Done;
use tokio::sync::oneshot;

/// The shell could not ask, or went away before the user answered.
pub(crate) struct NotAnswered;

/// Opens a dialog and waits for its answer.
pub(crate) async fn ask<T: Send + 'static>(open: impl FnOnce(Done<T>)) -> Result<T, NotAnswered> {
    let (reply, answer) = oneshot::channel();
    open(Box::new(move |answer| {
        // Nobody waits any more once quitting has begun.
        let _ = reply.send(answer);
    }));

    answer
        .await
        .map_err(|_| NotAnswered)?
        .map_err(|_| NotAnswered)
}
