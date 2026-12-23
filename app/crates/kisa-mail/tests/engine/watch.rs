//! When the engine waits on a server for news of the Inbox, and what it does with each kind.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use kisa_mail::ids::Uid;
use kisa_mail::mutations::set_thread_read;
use kisa_mail::session::WatchOutcome;
use kisa_mail::store::ThreadChanges;
use kisa_mail::sync::{Discovery, DriftMemory, SyncObserver, SyncScope};
use kisa_mail::watch::{
    Arrivals, MailboxWatchOptions, MailboxWatchOutcome, WatchTarget, WatchTargets, watch_for_news,
    watch_targets, watch_together,
};
use kisa_mail::{Fut, MailError};
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::support::harness::{
    ALL_MAIL, Account, ICLOUD_CAPABILITIES, ICLOUD_MAILBOXES, account_id, folder, generic_message,
    gmail_message, with_labels,
};

/// What a wait's refreshes changed, and when each was reported.
#[derive(Clone, Default)]
struct Refreshes(Arc<Mutex<Vec<(Instant, ThreadChanges)>>>);

impl Refreshes {
    fn changes(&self) -> Vec<ThreadChanges> {
        let refreshes = self.0.lock().expect("no panic holds it");
        refreshes
            .iter()
            .map(|(_, changes)| changes.clone())
            .collect()
    }

    fn times(&self) -> Vec<Instant> {
        let refreshes = self.0.lock().expect("no panic holds it");
        refreshes.iter().map(|(at, _)| *at).collect()
    }
}

impl SyncObserver for Refreshes {
    fn discovered<'s>(&'s self, _discovery: &'s Discovery) -> Fut<'s, ()> {
        panic!("a wait does not read the mailbox list")
    }

    fn refreshed<'s>(
        &'s self,
        _scope: &'s mut SyncScope<'_>,
        changes: ThreadChanges,
    ) -> Fut<'s, Result<(), MailError>> {
        let mut refreshes = self.0.lock().expect("no panic holds it");
        refreshes.push((Instant::now(), changes));

        Box::pin(std::future::ready(Ok(())))
    }

    fn salvaged(&self, _saved: ThreadChanges) -> Fut<'_, ()> {
        panic!("no refresh fails here")
    }
}

/// How a wait is begun.
#[derive(Clone)]
struct Setup {
    /// Whether it is the wait beside the Inbox's: on Sent, or on Gmail's All Mail.
    beside: bool,
    compare: bool,
    lock: Arc<tokio::sync::Mutex<()>>,
    refresh_spacing: Duration,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            beside: false,
            compare: true,
            lock: Arc::default(),
            refresh_spacing: Duration::ZERO,
        }
    }
}

/// A wait running on a connection of its own, as the engine runs it.
struct Wait {
    outcome: JoinHandle<MailboxWatchOutcome>,
    refreshes: Refreshes,
    stop: CancellationToken,
}

impl Wait {
    fn begin(account: &Account, setup: Setup) -> Self {
        let refreshes = Refreshes::default();
        let stop = CancellationToken::new();
        let mut account = account.beside();
        let (observer, stopped) = (refreshes.clone(), stop.clone());

        let outcome = tokio::spawn(async move {
            let Some(targets) = targets_of(&account) else {
                return MailboxWatchOutcome::Unavailable;
            };
            let target = if setup.beside {
                targets.extra.expect("a mailbox beside the Inbox")
            } else {
                targets.primary
            };
            let options = MailboxWatchOptions {
                compare: setup.compare,
                max: Duration::from_secs(300),
                refresh_spacing: setup.refresh_spacing,
                stop: stopped,
            };
            let mut drift = DriftMemory::default();
            let mut scope = account.scope();
            scope.cache_lock = Some(&setup.lock);
            scope.drift = Some(&mut drift);
            scope.observer = Some(&observer);

            watch_for_news(&mut scope, &target, options)
                .await
                .expect("the wait ends without a failure")
        });

        Self {
            outcome,
            refreshes,
            stop,
        }
    }

    /// Begins one and returns once the server has it waiting.
    async fn waiting(account: &Account, setup: Setup) -> Self {
        let began = account.server.next_watch();
        let wait = Self::begin(account, setup);
        began.await;

        wait
    }

    async fn ended(self) -> MailboxWatchOutcome {
        self.outcome.await.expect("the wait does not panic")
    }

    async fn stopped(self) -> MailboxWatchOutcome {
        self.stop.cancel();
        self.ended().await
    }
}

fn targets_of(account: &Account) -> Option<WatchTargets> {
    watch_targets(&account.store.mailboxes(&account_id()))
}

/// An account with two read messages in its Inbox, synced.
async fn synced(mut account: Account) -> (Account, [Uid; 2]) {
    let uids = ["first", "second"].map(|id| account.server.deliver("INBOX", generic_message(id)));
    account.sync_fully().await;

    (account, uids)
}

/// A Gmail account with one read message, synced.
async fn synced_gmail() -> (Account, Uid) {
    let mut account = Account::gmail();
    let uid = account
        .server
        .deliver(ALL_MAIL, gmail_message("200", "200"));
    account.sync_fully().await;

    (account, uid)
}

fn arrivals(wait: &Wait) -> Vec<usize> {
    let changes = wait.refreshes.changes();
    changes
        .iter()
        .map(|changes| changes.arrived.len())
        .collect()
}

// ---------------------------------------------------------------- The Inbox's wait

#[tokio::test]
async fn waits_in_the_inbox_and_ends_when_mail_arrives() {
    let (account, _) = synced(Account::icloud()).await;
    let wait = Wait::waiting(&account, Setup::default()).await;

    account.server.deliver("INBOX", generic_message("third"));

    assert_eq!(wait.ended().await, MailboxWatchOutcome::Arrived);
    assert_eq!(account.server.watches(), ["INBOX"]);
}

#[tokio::test]
async fn reports_mail_that_arrived_between_the_last_pass_and_the_wait_without_waiting() {
    let (account, _) = synced(Account::icloud()).await;
    account.server.deliver("INBOX", generic_message("third"));

    let wait = Wait::begin(&account, Setup::default());

    assert_eq!(wait.ended().await, MailboxWatchOutcome::Ahead);
    assert!(account.server.watches().is_empty());
}

// A server whose answers differ on every look would otherwise start a pass each time and never be
// waited on.
#[tokio::test]
async fn waits_without_comparing_once_that_comparison_has_started_a_pass() {
    let (account, _) = synced(Account::icloud()).await;
    account.server.deliver("INBOX", generic_message("third"));
    let setup = Setup {
        compare: false,
        ..Setup::default()
    };

    let wait = Wait::waiting(&account, setup).await;

    assert_eq!(wait.stopped().await, MailboxWatchOutcome::Quiet);
}

#[tokio::test]
async fn caches_a_flag_changed_elsewhere_when_the_server_reports_it_and_goes_on_waiting() {
    let (account, [first, _]) = synced(Account::icloud()).await;
    let wait = Wait::waiting(&account, Setup::default()).await;

    let again = account.server.next_watch();
    account.server.set_flags("INBOX", first, &[]);
    again.await;

    assert_eq!(account.unread_threads(), 1);
    let changes = wait.refreshes.changes();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].changed.len(), 1);
    assert_eq!(wait.stopped().await, MailboxWatchOutcome::Quiet);
}

#[tokio::test]
async fn drops_mail_removed_elsewhere_when_the_server_reports_it() {
    let (account, [first, second]) = synced(Account::icloud()).await;
    let wait = Wait::waiting(&account, Setup::default()).await;

    let again = account.server.next_watch();
    account.server.expunge("INBOX", second);
    again.await;

    assert_eq!(account.uids_in("INBOX"), [first]);
    assert_eq!(wait.stopped().await, MailboxWatchOutcome::Quiet);
}

// A repair of the cache must never run inside the user's own change, or between two waits on the
// server: those refresh a mailbox with the same code as a pass.
#[tokio::test]
async fn a_refresh_makes_none_of_a_passs_repairs() {
    let mut account = Account::icloud();
    account.server.deliver("INBOX", generic_message("first"));
    account.server.skip_uids("INBOX", 1);
    account.server.deliver("INBOX", generic_message("second"));
    account.sync_fully().await;
    account.store.add_ghost_copy(&account_id(), "INBOX", 1, 2);
    let wait = Wait::waiting(&account, Setup::default()).await;

    let again = account.server.next_watch();
    account.server.set_flags("INBOX", 1, &[]);
    again.await;
    assert_eq!(wait.stopped().await, MailboxWatchOutcome::Quiet);

    assert_eq!(account.unread_threads(), 1);
    assert_eq!(account.uids_in("INBOX"), [1, 2, 3]);
}

// The server tells the waiting connection about a change Kisa made on its other one, often before
// that change has reached the cache. The refresh waits its turn, finds the cache already right,
// and tells the windows nothing.
#[tokio::test]
async fn waits_for_a_change_kisa_is_making_itself_then_finds_nothing_to_write() {
    let (mut account, _) = synced(Account::icloud()).await;
    let setup = Setup::default();
    let wait = Wait::waiting(&account, setup.clone()).await;
    let (_, thread) = account.ids("first");

    let again = account.server.next_watch();
    let turn = setup.lock.lock().await;
    set_thread_read(&mut account.scope(), &thread, false)
        .await
        .expect("it is marked");
    // The tests' runtime has one thread, so this lets the wait go as far as it can by itself.
    for _ in 0..100 {
        tokio::task::yield_now().await;
    }
    assert!(wait.refreshes.changes().is_empty());
    drop(turn);
    again.await;

    assert_eq!(account.unread_threads(), 1);
    assert_eq!(wait.refreshes.changes(), [ThreadChanges::default()]);
    assert_eq!(wait.stopped().await, MailboxWatchOutcome::Quiet);
}

// Outlook: nothing says which flags changed, so the newest copies are read.
#[tokio::test]
async fn reads_the_newest_copies_flags_again_on_a_server_without_mod_sequences() {
    let (account, [first, _]) = synced(Account::outlook()).await;
    let wait = Wait::waiting(&account, Setup::default()).await;
    account.server.forget_fetches();

    let again = account.server.next_watch();
    account.server.set_flags("INBOX", first, &[]);
    again.await;

    assert_eq!(account.unread_threads(), 1);
    let fetches = account.server.fetches();
    let [fetch] = fetches.as_slice() else {
        panic!("one fetch reads the newest copies");
    };
    assert_eq!((fetch.path.as_str(), fetch.changed_since), ("INBOX", None));
    assert_eq!(wait.stopped().await, MailboxWatchOutcome::Quiet);
}

// The pass that follows takes mail the refresh cached as known, so the refresh's own report is the
// only word of its arrival.
#[tokio::test]
async fn ends_when_a_refresh_is_the_first_to_see_new_mail_and_says_so() {
    let (account, [first, _]) = synced(Account::icloud()).await;
    let wait = Wait::waiting(&account, Setup::default()).await;
    let refreshes = wait.refreshes.clone();

    account.server.set_flags("INBOX", first, &[]);
    account.server.deliver("INBOX", generic_message("third"));

    assert_eq!(wait.ended().await, MailboxWatchOutcome::Arrived);
    let changes = refreshes.changes();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].arrived, [account.ids("third").0]);
}

#[tokio::test]
async fn gives_way_at_once_when_asked_to_stop_while_a_refresh_is_held_back() {
    let (account, [first, second]) = synced(Account::icloud()).await;
    let setup = Setup {
        refresh_spacing: Duration::from_secs(3600),
        ..Setup::default()
    };
    let wait = Wait::waiting(&account, setup).await;
    let refreshes = wait.refreshes.clone();

    let again = account.server.next_watch();
    account.server.set_flags("INBOX", first, &[]);
    again.await;
    account.server.set_flags("INBOX", second, &[]);

    assert_eq!(wait.stopped().await, MailboxWatchOutcome::Quiet);
    assert_eq!(refreshes.changes().len(), 1);
    assert_eq!(account.unread_threads(), 1);
}

const SPACING: Duration = Duration::from_secs(2);

/// Two changes reported to a wait that spaces its refreshes, the second after `pause`; returns how
/// long after the first refresh the second came. The clock is paused, so it moves only when
/// everything waits for it.
async fn time_between_refreshes(pause: Duration) -> Duration {
    let (account, [first, second]) = synced(Account::icloud()).await;
    let setup = Setup {
        refresh_spacing: SPACING,
        ..Setup::default()
    };
    let wait = Wait::waiting(&account, setup).await;
    let again = account.server.next_watch();
    account.server.set_flags("INBOX", first, &[]);
    again.await;
    tokio::time::advance(pause).await;
    let once_more = account.server.next_watch();
    account.server.set_flags("INBOX", second, &[]);
    once_more.await;

    let times = wait.refreshes.times();
    assert_eq!(times.len(), 2);
    assert_eq!(wait.stopped().await, MailboxWatchOutcome::Quiet);

    times[1] - times[0]
}

#[tokio::test(start_paused = true)]
async fn holds_a_second_refresh_back_until_the_spacing_has_passed() {
    let between = time_between_refreshes(Duration::ZERO).await;

    assert!(between >= SPACING && between < SPACING + Duration::from_millis(10));
}

#[tokio::test(start_paused = true)]
async fn refreshes_again_at_once_when_the_spacing_has_passed() {
    let pause = SPACING * 3;

    let between = time_between_refreshes(pause).await;

    assert!(between >= pause && between < pause + Duration::from_millis(10));
}

#[tokio::test(start_paused = true)]
async fn ends_quietly_when_nothing_is_reported_for_its_length() {
    let (account, _) = synced(Account::icloud()).await;
    let began = Instant::now();

    let wait = Wait::begin(&account, Setup::default());

    assert_eq!(wait.ended().await, MailboxWatchOutcome::Quiet);
    assert!(began.elapsed() >= Duration::from_secs(300));
    assert_eq!(account.server.watches(), ["INBOX"]);
}

#[tokio::test]
async fn does_not_wait_on_a_server_without_idle() {
    let account = Account::generic(ICLOUD_MAILBOXES, &["CONDSTORE"]);
    let (account, _) = synced(account).await;

    let wait = Wait::begin(&account, Setup::default());

    assert_eq!(wait.ended().await, MailboxWatchOutcome::Unavailable);
    assert!(account.server.watches().is_empty());
}

// ---------------------------------------------------------------- Gmail

#[tokio::test]
async fn on_gmail_compares_all_mail_which_is_what_a_pass_reads() {
    let (account, _) = synced_gmail().await;
    account
        .server
        .deliver(ALL_MAIL, gmail_message("201", "201"));

    let wait = Wait::begin(&account, Setup::default());

    assert_eq!(wait.ended().await, MailboxWatchOutcome::Ahead);
    assert!(account.server.watches().is_empty());
}

#[tokio::test]
async fn on_gmail_waits_in_the_inbox_which_is_what_the_server_reports_on() {
    let (account, _) = synced_gmail().await;
    let wait = Wait::waiting(&account, Setup::default()).await;

    account.server.report("INBOX", WatchOutcome::Arrived);

    assert_eq!(wait.ended().await, MailboxWatchOutcome::Arrived);
    assert_eq!(account.server.watches(), ["INBOX"]);
}

#[tokio::test]
async fn on_gmail_answers_a_report_on_the_inbox_by_reading_all_mails_changes() {
    let (account, uid) = synced_gmail().await;
    let wait = Wait::waiting(&account, Setup::default()).await;

    let again = account.server.next_watch();
    account.server.set_flags(ALL_MAIL, uid, &[]);
    account.server.report("INBOX", WatchOutcome::Changed);
    again.await;

    assert!(account.thread("200").is_unread);
    assert_eq!(wait.stopped().await, MailboxWatchOutcome::Quiet);
}

// ---------------------------------------------------------------- Which mailboxes

fn target(arrivals: Arrivals, path: &str, cached_path: &str) -> WatchTarget {
    WatchTarget {
        arrivals,
        cached_path: Some(cached_path.to_owned()),
        path: path.to_owned(),
    }
}

#[tokio::test]
async fn waits_on_sent_beside_the_inbox_where_the_inbox_is_synced() {
    let (account, _) = synced(Account::icloud()).await;

    assert_eq!(
        targets_of(&account),
        Some(WatchTargets {
            extra: Some(target(Arrivals::Refresh, "Sent Messages", "Sent Messages")),
            primary: target(Arrivals::Pass, "INBOX", "INBOX"),
        })
    );
}

#[tokio::test]
async fn waits_on_all_mail_beside_the_inbox_on_gmail_and_reads_it_for_both() {
    let (account, _) = synced_gmail().await;

    assert_eq!(
        targets_of(&account),
        Some(WatchTargets {
            extra: Some(target(Arrivals::Refresh, ALL_MAIL, ALL_MAIL)),
            primary: target(Arrivals::Pass, "INBOX", ALL_MAIL),
        })
    );
}

#[tokio::test]
async fn waits_on_the_inbox_alone_where_no_folder_is_known_to_be_sent() {
    let mailboxes = [folder("INBOX"), folder("Receipts")];
    let (account, _) = synced(Account::generic(&mailboxes, ICLOUD_CAPABILITIES)).await;

    assert_eq!(
        targets_of(&account),
        Some(WatchTargets {
            extra: None,
            primary: target(Arrivals::Pass, "INBOX", "INBOX"),
        })
    );
}

#[test]
fn has_nothing_to_wait_on_before_the_accounts_mailboxes_are_known() {
    assert_eq!(watch_targets(&[]), None);
}

// ---------------------------------------------------------------- The wait beside the Inbox's

fn beside() -> Setup {
    Setup {
        beside: true,
        ..Setup::default()
    }
}

// Kisa's own sent copies land in Sent, and on Gmail every save of a draft written elsewhere lands
// in All Mail: a pass for each would never rest.
#[tokio::test]
async fn caches_mail_that_arrives_beside_the_inbox_in_place_and_goes_on_waiting() {
    let (account, _) = synced(Account::icloud()).await;
    let wait = Wait::waiting(&account, beside()).await;

    let again = account.server.next_watch();
    account
        .server
        .deliver("Sent Messages", generic_message("sent"));
    again.await;

    assert_eq!(account.uids_in("Sent Messages").len(), 1);
    assert_eq!(arrivals(&wait), [1]);
    assert_eq!(wait.stopped().await, MailboxWatchOutcome::Quiet);
}

#[tokio::test]
async fn caches_mail_that_is_already_beside_the_inbox_before_it_waits() {
    let (account, _) = synced(Account::icloud()).await;
    account
        .server
        .deliver("Sent Messages", generic_message("sent"));

    let wait = Wait::waiting(&account, beside()).await;

    assert_eq!(account.uids_in("Sent Messages").len(), 1);
    assert_eq!(account.server.watches(), ["Sent Messages"]);
    assert_eq!(wait.stopped().await, MailboxWatchOutcome::Quiet);
}

#[tokio::test]
async fn waits_on_all_mail_for_gmail_and_reads_what_arrives_there() {
    let (account, _) = synced_gmail().await;
    let wait = Wait::waiting(&account, beside()).await;

    let again = account.server.next_watch();
    let archived = with_labels(gmail_message("201", "201"), &[]);
    account.server.deliver(ALL_MAIL, archived);
    again.await;

    assert!(!account.thread("201").places.is_in_inbox);
    assert_eq!(account.server.watches(), [ALL_MAIL, ALL_MAIL]);
    assert_eq!(wait.stopped().await, MailboxWatchOutcome::Quiet);
}

// ---------------------------------------------------------------- Both together

/// How each wait ended, by name.
type Log = Arc<Mutex<Vec<&'static str>>>;

fn sorted(log: &Log) -> Vec<&'static str> {
    let mut entries = log.lock().expect("no panic holds it").clone();
    entries.sort_unstable();
    entries
}

/// Logs that a wait was dropped, unless it ended first.
struct Dropped(Log, Option<&'static str>);

impl Drop for Dropped {
    fn drop(&mut self) {
        if let Some(name) = self.1 {
            self.0.lock().expect("no panic holds it").push(name);
        }
    }
}

/// A wait that ends only when asked to, and says how it ended.
async fn until_stopped(
    log: Log,
    names: [&'static str; 2],
    stop: CancellationToken,
) -> Result<MailboxWatchOutcome, &'static str> {
    let [stopped, dropped] = names;
    let mut guard = Dropped(log, Some(dropped));
    stop.cancelled().await;
    guard.1 = Some(stopped);

    Ok(MailboxWatchOutcome::Quiet)
}

const INBOX: [&str; 2] = ["inbox stopped", "inbox dropped"];
const BESIDE: [&str; 2] = ["beside stopped", "beside dropped"];

// Dropping a wait loses its connection; the next pass only needs it to finish.
#[tokio::test]
async fn asks_the_wait_beside_the_inboxs_to_stop_when_that_one_ends_and_waits_for_it() {
    for ended in [Ok(MailboxWatchOutcome::Arrived), Err("connection lost")] {
        let log = Log::default();

        let outcome = watch_together(
            &CancellationToken::new(),
            |_| async { ended },
            |stop| until_stopped(Arc::clone(&log), BESIDE, stop),
        )
        .await;

        assert_eq!(outcome, ended);
        assert_eq!(sorted(&log), ["beside stopped"]);
    }
}

// A third connection the server refuses must cost nothing: the account then behaves as it did with
// one wait.
#[tokio::test]
async fn keeps_the_inboxs_wait_going_when_the_one_beside_it_fails() {
    let stop = CancellationToken::new();
    let (news, arrived) = tokio::sync::oneshot::channel();
    let beside_ended = CancellationToken::new();
    let asked = Arc::new(Mutex::new(None));
    let halt = Arc::clone(&asked);
    let failing = beside_ended.clone();

    let both = tokio::spawn(async move {
        watch_together(
            &stop,
            |token| {
                *halt.lock().expect("no panic holds it") = Some(token);

                async { arrived.await.expect("news arrives") }
            },
            |_| async move {
                failing.cancel();

                Err::<(), _>("refused")
            },
        )
        .await
    });
    beside_ended.cancelled().await;
    // The one beside has ended; anything that follows from it has run once this yields.
    tokio::task::yield_now().await;
    let token = asked.lock().expect("no panic holds it").clone();
    assert!(!token.expect("the Inbox's wait began").is_cancelled());

    news.send(MailboxWatchOutcome::Arrived).expect("it waits");
    assert_eq!(both.await.expect("no panic"), MailboxWatchOutcome::Arrived);
}

#[tokio::test]
async fn asks_every_wait_to_stop_when_it_is_told_to_stop() {
    let log = Log::default();
    let stop = CancellationToken::new();
    stop.cancel();

    let outcome = watch_together(
        &stop,
        |stop| until_stopped(Arc::clone(&log), INBOX, stop),
        |stop| until_stopped(Arc::clone(&log), BESIDE, stop),
    )
    .await;

    assert_eq!(outcome, Ok(MailboxWatchOutcome::Quiet));
    assert_eq!(sorted(&log), ["beside stopped", "inbox stopped"]);
}

// Quit and disconnect: the connections are about to be closed.
#[tokio::test]
async fn dropped_drops_every_wait() {
    let log = Log::default();
    let stop = CancellationToken::new();
    let both = watch_together(
        &stop,
        |stop| until_stopped(Arc::clone(&log), INBOX, stop),
        |stop| until_stopped(Arc::clone(&log), BESIDE, stop),
    );

    tokio::select! {
        biased;
        _ = both => panic!("nobody asked them to stop"),
        () = std::future::ready(()) => {}
    }

    assert_eq!(sorted(&log), ["beside dropped", "inbox dropped"]);
}
