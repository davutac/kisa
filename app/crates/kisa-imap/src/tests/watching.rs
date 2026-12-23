use std::time::Duration;

use kisa_mail::errors::MailError;
use kisa_mail::session::{ImapSession as _, WatchOptions, WatchOutcome};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::server::{Line, SILENCE, Server};
use crate::limits;
use crate::session::Session;

const MAX: Duration = Duration::from_secs(5 * 60);
const IDLE: &str = "IMAP4rev1 AUTH=PLAIN IDLE";

type Watched = Result<WatchOutcome, MailError>;

/// A server that runs IDLE, with three messages in every mailbox.
fn server() -> Server {
    Server::new(IDLE)
}

async fn watch(session: &mut Session, stop: &CancellationToken) -> Watched {
    let options = WatchOptions {
        max: MAX,
        stop: stop.clone(),
    };
    session.watch("INBOX", options).await
}

/// Waits while `meanwhile` happens once the server runs IDLE.
async fn watch_while(
    server: Server,
    meanwhile: impl AsyncFnOnce(&Line, &CancellationToken),
) -> (Watched, Vec<String>, Session) {
    let (mut session, line) = server.session().await;
    let stop = CancellationToken::new();

    let (outcome, ()) = tokio::join!(watch(&mut session, &stop), async {
        line.hears("IDLE").await;
        meanwhile(&line, &stop).await;
    });

    (outcome, line.heard(), session)
}

fn is_lost(outcome: &Watched) -> bool {
    matches!(outcome, Err(MailError::Connection { .. }))
}

const WHOLE_WAIT: [&str; 3] = [r#"EXAMINE "INBOX""#, "IDLE", "DONE"];

fn idling() -> Server {
    server().on("DONE", &["$ OK\r\n"])
}

#[tokio::test(start_paused = true)]
async fn ends_when_mail_arrives() {
    let (outcome, heard, session) = watch_while(idling(), async |line, _| {
        // The same count again says nothing.
        line.says("* 3 EXISTS\r\n* 0 RECENT\r\n* 4 EXISTS\r\n");
    })
    .await;

    assert_eq!(outcome, Ok(WatchOutcome::Arrived));
    assert_eq!(heard, WHOLE_WAIT);
    assert!(session.is_usable());
}

#[tokio::test(start_paused = true)]
async fn ends_as_a_change_on_anything_else() {
    for report in [
        "* 2 EXPUNGE\r\n",
        "* 2 FETCH (FLAGS (\\Seen))\r\n",
        "* 2 EXISTS\r\n",
        "* VANISHED 12\r\n",
    ] {
        let (outcome, heard, _) = watch_while(idling(), async |line, _| line.says(report)).await;

        assert_eq!(outcome, Ok(WatchOutcome::Changed), "{report}");
        assert_eq!(heard, WHOLE_WAIT);
    }
}

/// A quiet IDLE is ended and started again, which shows that the connection still works.
#[tokio::test(start_paused = true)]
async fn ends_quietly_when_its_time_is_up() {
    let begun = Instant::now();
    let (outcome, heard, session) = watch_while(idling(), async |_, _| {}).await;

    assert_eq!(outcome, Ok(WatchOutcome::Quiet));
    assert_eq!(begun.elapsed(), MAX);
    assert_eq!(
        heard,
        [
            r#"EXAMINE "INBOX""#,
            "IDLE",
            "DONE",
            "IDLE",
            "DONE",
            "IDLE",
            "DONE"
        ]
    );
    assert!(session.is_usable());
}

#[tokio::test(start_paused = true)]
async fn ends_quietly_when_asked_to_and_leaves_the_connection_free() {
    let (outcome, heard, mut session) = watch_while(idling(), async |_, stop| stop.cancel()).await;

    assert_eq!(outcome, Ok(WatchOutcome::Quiet));
    assert_eq!(heard, WHOLE_WAIT);
    assert!(session.list_mailboxes().await.is_ok());
}

#[tokio::test(start_paused = true)]
async fn sends_nothing_when_asked_to_stop_first() {
    let (mut session, line) = idling().session().await;
    let stop = CancellationToken::new();
    stop.cancel();

    assert_eq!(watch(&mut session, &stop).await, Ok(WatchOutcome::Quiet));
    assert_eq!(line.heard(), Vec::<String>::new());
}

/// `DONE` sent too early would be read as a command, and the IDLE would go on.
#[tokio::test(start_paused = true)]
async fn waits_for_the_idle_to_run_before_ending_it() {
    let server = idling().on("IDLE", &[SILENCE]);
    let (outcome, heard, _) = watch_while(server, async |line, stop| {
        stop.cancel();
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert!(!line.heard().contains(&"DONE".into()));
        line.says("+ idling\r\n");
    })
    .await;

    assert_eq!(outcome, Ok(WatchOutcome::Quiet));
    assert_eq!(heard, ["DONE"]);
}

#[tokio::test(start_paused = true)]
async fn waits_by_the_clock_when_the_server_will_not_run_idle() {
    let begun = Instant::now();
    let server = server().on("IDLE", &["$ NO not here\r\n"]);
    let (outcome, heard, session) = watch_while(server, async |_, _| {}).await;

    assert_eq!(outcome, Ok(WatchOutcome::Quiet));
    assert_eq!(begun.elapsed(), MAX);
    assert_eq!(heard[..3], [r#"EXAMINE "INBOX""#, "IDLE", "NOOP"]);
    assert_eq!(heard.iter().filter(|command| *command == "IDLE").count(), 1);
    assert!(session.is_usable());

    // What the server says when asked counts too.
    let server = server_refusing_idle_with_news();
    let (outcome, ..) = watch_while(server, async |_, _| {}).await;
    assert_eq!(outcome, Ok(WatchOutcome::Arrived));
}

fn server_refusing_idle_with_news() -> Server {
    server()
        .on("IDLE", &["$ BAD\r\n"])
        .on("NOOP", &["* 5 EXISTS\r\n$ OK\r\n"])
}

#[tokio::test(start_paused = true)]
async fn starts_the_idle_again_when_the_server_ended_it() {
    let server = idling().on(
        "IDLE",
        &["+ idling\r\n$ OK\r\n", "+ idling\r\n* 4 EXISTS\r\n"],
    );
    let (outcome, heard, _) = watch_while(server, async |_, _| {}).await;

    assert_eq!(outcome, Ok(WatchOutcome::Arrived));
    assert_eq!(heard, [r#"EXAMINE "INBOX""#, "IDLE", "IDLE", "DONE"]);
}

/// A server that ends every IDLE at once must not make Kisa ask without a pause.
#[tokio::test(start_paused = true)]
async fn does_not_spin_when_every_idle_ends_at_once() {
    let begun = Instant::now();
    let server = server().on("IDLE", &["+ idling\r\n$ OK\r\n"]);
    let (outcome, heard, _) = watch_while(server, async |_, _| {}).await;

    assert_eq!(outcome, Ok(WatchOutcome::Quiet));
    assert_eq!(begun.elapsed(), MAX);
    assert!(heard.len() < 12, "{heard:?}");
}

#[tokio::test(start_paused = true)]
async fn fails_when_the_connection_is_lost() {
    let (outcome, _, session) = watch_while(idling(), async |line, _| line.hangs_up()).await;
    assert!(is_lost(&outcome));
    assert!(!session.is_usable());

    let (outcome, ..) = watch_while(idling(), async |line, _| {
        line.says("* BYE idle for too long\r\n");
    })
    .await;
    assert!(is_lost(&outcome));
}

/// A connection that died while the computer slept answers nothing.
#[tokio::test(start_paused = true)]
async fn gives_up_on_a_server_that_does_not_end_the_idle() {
    let begun = Instant::now();
    let server = server().on("DONE", &[SILENCE]);
    let (outcome, _, session) = watch_while(server, async |_, stop| stop.cancel()).await;

    assert!(is_lost(&outcome));
    assert_eq!(begun.elapsed(), limits::IDLE_END);
    assert!(!session.is_usable());
}

/// Quit and disconnect close the connection next, and must not wait on a server that may be
/// gone.
#[tokio::test(start_paused = true)]
async fn dropped_it_says_nothing_to_the_server() {
    for is_ending in [false, true] {
        let (mut session, line) = server().on("DONE", &[SILENCE]).session().await;
        let stop = CancellationToken::new();

        tokio::select! {
            biased;
            outcome = watch(&mut session, &stop) => panic!("{outcome:?}"),
            () = async {
                line.hears("IDLE").await;
                if is_ending {
                    stop.cancel();
                    line.hears("DONE").await;
                }
            } => {}
        }
        line.heard();
        assert!(!session.is_usable());

        Box::new(session).close().await;
        line.ends().await;
        assert_eq!(line.heard(), Vec::<String>::new());
    }
}
