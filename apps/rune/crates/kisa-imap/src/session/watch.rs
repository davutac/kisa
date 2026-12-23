//! Waiting in `IDLE` (RFC 2177) for the server to report something.

use kisa_mail::session::{WatchOptions, WatchOutcome};
use tokio::time::{Instant, sleep_until, timeout};
use tokio_util::sync::CancellationToken;

use super::Session;
use super::mailboxes::Access;
use crate::command::Command;
use crate::connection::{Connection, Step};
use crate::failure::Failure;
use crate::limits;
use crate::response::Response;

/// How one stretch of waiting ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stretch {
    Reported(WatchOutcome),
    /// Its time was up, or the caller asked for the end.
    Over,
    /// The server ended an IDLE nobody asked it to end.
    Cut,
    /// The server would not run IDLE.
    Refused,
}

impl Session {
    /// Waits in `path` until the server reports anything, the time is up or the caller asks for
    /// the end; the connection is free again after each. Dropping the future instead sends
    /// nothing and leaves the connection unusable, for a caller about to close it.
    pub(super) async fn watch_mailbox(
        &mut self,
        path: &str,
        options: WatchOptions,
    ) -> Result<WatchOutcome, Failure> {
        let WatchOptions { max, stop } = options;

        if stop.is_cancelled() {
            return Ok(WatchOutcome::Quiet);
        }

        self.open(path, Access::Read, None).await?;

        // Left alone past its token's expiry, the server would end the connection.
        let until_expiry = self
            .remaining()
            .map(|remaining| remaining.saturating_sub(limits::EXPIRY_LEAD));
        let deadline = Instant::now() + until_expiry.map_or(max, |remaining| max.min(remaining));
        let connection = self.connection()?;

        // An IDLE runs again as often as its length fits into the wait. One that keeps ending
        // at once must not spin, so after that the clock alone ends the wait.
        let mut runs = max.div_duration_f64(limits::IDLE_RUN).ceil() as u64 + 2;

        while !stop.is_cancelled() && Instant::now() < deadline {
            let end = deadline.min(Instant::now() + limits::IDLE_RUN);
            let can_idle = connection.has("IDLE") && !connection.refuses_idle && runs > 0;

            let stretch = if can_idle {
                runs -= 1;
                idle(connection, end, &stop).await
            } else {
                poll(connection, end, &stop).await
            };

            match connection.close_on(stretch)? {
                Stretch::Reported(outcome) => return Ok(outcome),
                Stretch::Refused => runs = 0,
                Stretch::Over | Stretch::Cut => {}
            }
        }

        Ok(WatchOutcome::Quiet)
    }
}

/// Runs one IDLE, ended by `end` at the latest. An error means the connection cannot go on.
async fn idle(
    connection: &mut Connection,
    end: Instant,
    stop: &CancellationToken,
) -> Result<Stretch, Failure> {
    let tag = connection.begin()?;
    connection
        .write(format!("{tag} IDLE\r\n").as_bytes())
        .await?;
    connection.flush().await?;

    let mut is_running = false;
    let mut report = None;

    while report.is_none() {
        let frame = tokio::select! {
            biased;
            () = stop.cancelled() => break,
            () = sleep_until(end) => break,
            frame = connection.next_frame() => frame?,
        };

        match accept(connection, &frame, &tag, &mut report)? {
            Step::Continue(_) => is_running = true,
            Step::Done(ended) => return Ok(to_stretch(connection, &ended, report)),
            Step::Other => {}
        }
    }

    let ending = async {
        let mut ignored = None;

        // `DONE` before the server listens for it would be read as a command.
        while !is_running {
            let frame = connection.next_frame().await?;

            match accept(connection, &frame, &tag, &mut ignored)? {
                Step::Continue(_) => is_running = true,
                Step::Done(ended) => return Ok(to_stretch(connection, &ended, report)),
                Step::Other => {}
            }
        }

        connection.write(b"DONE\r\n").await?;
        connection.flush().await?;

        loop {
            let frame = connection.next_frame().await?;

            if let Step::Done(_) = accept(connection, &frame, &tag, &mut ignored)? {
                return Ok(report.map_or(Stretch::Over, Stretch::Reported));
            }
        }
    };

    timeout(limits::IDLE_END, ending)
        .await
        .unwrap_or(Err(Failure::Lost))
}

fn to_stretch(
    connection: &mut Connection,
    ended: &Result<(), Failure>,
    report: Option<WatchOutcome>,
) -> Stretch {
    match (ended, report) {
        (_, Some(report)) => Stretch::Reported(report),
        (Ok(()), None) => Stretch::Cut,
        (Err(failure), None) => {
            // A server too busy for it now may run it another time.
            connection.refuses_idle |= matches!(failure, Failure::Refused(_));
            Stretch::Refused
        }
    }
}

/// Waits without IDLE, and asks at the end whether anything happened: that is when a server
/// may say so, and shows whether the connection still works.
async fn poll(
    connection: &mut Connection,
    end: Instant,
    stop: &CancellationToken,
) -> Result<Stretch, Failure> {
    let mut report = None;

    while report.is_none() {
        let frame = tokio::select! {
            biased;
            () = stop.cancelled() => break,
            () = sleep_until(end) => break,
            frame = connection.next_frame() => frame?,
        };

        accept(connection, &frame, "", &mut report)?;
    }

    let mut before = count(connection);
    let mut on_response = |response: &Response<'_>| {
        note(response, &mut before, &mut report);
        Ok(())
    };
    let asking = connection.run_with(Command::new("NOOP"), &mut on_response);

    match timeout(limits::IDLE_END, asking).await {
        // Refusing to do nothing is an answer all the same.
        Ok(Ok(()) | Err(Failure::Refused(_) | Failure::Throttled { .. })) => {
            Ok(report.map_or(Stretch::Over, Stretch::Reported))
        }
        Ok(Err(failure)) => Err(failure),
        Err(_) => Err(Failure::Lost),
    }
}

fn count(connection: &Connection) -> u32 {
    connection.selected.as_ref().map_or(0, |open| open.exists)
}

fn accept(
    connection: &mut Connection,
    frame: &[u8],
    tag: &str,
    report: &mut Option<WatchOutcome>,
) -> Result<Step, Failure> {
    let mut before = count(connection);

    connection.accept(frame, tag, &mut |response| {
        note(response, &mut before, report);
        Ok(())
    })
}

/// Keeps the first report. A message count that rose is mail arriving; every other report is a
/// change to mail already there. The same count again is no report.
fn note(response: &Response<'_>, before: &mut u32, report: &mut Option<WatchOutcome>) {
    let outcome = match response {
        Response::Exists(count) => {
            let earlier = std::mem::replace(before, *count);

            match count.cmp(&earlier) {
                std::cmp::Ordering::Greater => WatchOutcome::Arrived,
                std::cmp::Ordering::Less => WatchOutcome::Changed,
                std::cmp::Ordering::Equal => return,
            }
        }
        Response::Expunge => {
            *before = before.saturating_sub(1);
            WatchOutcome::Changed
        }
        Response::Fetch(_) => WatchOutcome::Changed,
        Response::Data { name, .. } if name.eq_ignore_ascii_case(b"VANISHED") => {
            WatchOutcome::Changed
        }
        _ => return,
    };

    report.get_or_insert(outcome);
}
