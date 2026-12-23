//! The real store in a temporary folder, beside a mail server that answers as told.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kisa_contracts::{
    AccountId, DraftAttachment, DraftId, DraftInput, DraftKind, HtmlAndText, KisaEvent,
    OutcomeKind, ScheduleRequest, ScheduledKey, UserFile, WindowId,
};
use kisa_db::rusqlite::params;
use kisa_db::{DatabaseKey, Db, DbOptions, Lane, Mode};
use kisa_mail::Fut;
use kisa_send::attachments::{OutgoingAttachments, OwnedAttachments};
use kisa_send::drafts::{Drafts, OpenWindows};
use kisa_send::mail_send::NewMail;
use kisa_send::scheduled::{
    DeliveryFailure, OutcomePresenter, ScheduledDelivery, ScheduledMail, SentLookup,
};
use tempfile::TempDir;
use tokio::time::{Instant, sleep};
use tokio_util::sync::CancellationToken;

pub const NOW: i64 = 1_800_000_000_000;
pub const WINDOW: WindowId = WindowId(1);
pub const OTHER_WINDOW: WindowId = WindowId(2);
pub const MINUTE: i64 = 60_000;

struct Windows;

impl OpenWindows for Windows {
    fn ids(&self) -> Vec<WindowId> {
        vec![WINDOW, OTHER_WINDOW]
    }
}

/// Wall-clock time that passes with tokio's.
struct Time(Instant);

impl Time {
    fn now(&self) -> i64 {
        NOW + i64::try_from(self.0.elapsed().as_millis()).expect("a short test")
    }
}

pub struct App {
    pub attachments: Arc<OutgoingAttachments>,
    pub db: Db,
    pub drafts: Arc<Drafts>,
    pub events: Arc<Mutex<Vec<KisaEvent>>>,
    pub files: TempDir,
    pub scheduled: Arc<ScheduledMail>,
    pub server: Arc<Server>,
    time: Arc<Time>,
}

pub fn account(id: &str) -> AccountId {
    AccountId::new(id).expect("an account id")
}

pub fn key(id: &str) -> ScheduledKey {
    ScheduledKey {
        account_id: account("one@example.com"),
        draft_id: DraftId::new(id).expect("a draft id"),
    }
}

pub fn draft(key: &ScheduledKey) -> DraftInput {
    DraftInput {
        account_id: Some(key.account_id.clone()),
        attachments: Vec::new(),
        bcc: Vec::new(),
        body: HtmlAndText {
            html: "<p>Hello</p>".to_owned(),
            text: "Hello".to_owned(),
        },
        cc: Vec::new(),
        id: key.draft_id.clone(),
        kind: DraftKind::New,
        message_id: None,
        signature: None,
        signature_removed: false,
        subject: "Hello".to_owned(),
        thread_id: None,
        to: vec!["friend@example.com".to_owned()],
    }
}

impl App {
    pub async fn start() -> Self {
        let files = tempfile::tempdir().expect("a temporary folder");
        let time = Arc::new(Time(Instant::now()));
        let clock = {
            let time = Arc::clone(&time);
            Arc::new(move || time.now()) as kisa_db::Clock
        };
        let options = DbOptions {
            clock: Arc::clone(&clock),
            mode: Mode::Inline,
            path: files.path().join("mail.sqlite"),
        };
        let db = Db::open(options, DatabaseKey::from_bytes(&[7; 32]).expect("a key"))
            .expect("the database opens");
        db.write(Lane::Foreground, "Could not prepare", |transaction, _| {
            transaction.execute(
                "INSERT INTO mail_accounts (account_id, created_at, credentials, dialect,
                   email, imap_host, imap_port, imap_security, provider, smtp_host, smtp_port,
                   smtp_security, sort_order, updated_at, username)
                 VALUES (?1, 0, x'00', 'gmail', ?1, 'imap', 993, 'tls', 'gmail', 'smtp',
                   465, 'tls', 0, 0, ?1)",
                params!["one@example.com"],
            )
        })
        .await
        .expect("the account is added");
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = {
            let events = Arc::clone(&events);
            Arc::new(move |event| events.lock().expect("no panic").push(event))
        };
        let attachments = Arc::new(OutgoingAttachments::default());
        let drafts = Arc::new(Drafts::new(
            db.clone(),
            Arc::clone(&attachments),
            Arc::new(OwnedAttachments::new(files.path())),
            Arc::new(Windows),
            sink,
        ));

        Self {
            attachments,
            db,
            events,
            scheduled: Arc::new(ScheduledMail::new(Arc::clone(&drafts), clock)),
            drafts,
            files,
            server: Arc::new(Server {
                time: Arc::clone(&time),
                state: Mutex::default(),
            }),
            time,
        }
    }

    pub fn now(&self) -> i64 {
        self.time.now()
    }

    pub async fn schedule(&self, id: &str, after_ms: i64) {
        self.schedule_draft(draft(&key(id)), after_ms).await;
    }

    pub async fn schedule_draft(&self, draft: DraftInput, after_ms: i64) {
        let request = ScheduleRequest {
            key: ScheduledKey {
                account_id: draft.account_id.clone().expect("an account"),
                draft_id: draft.id.clone(),
            },
            draft,
            scheduled_at: self.now() + after_ms,
        };
        self.scheduled
            .schedule(WINDOW, request)
            .await
            .expect("it is scheduled");
    }

    pub fn attach(&self, name: &str, contents: &str) -> (PathBuf, DraftAttachment) {
        let path = self.files.path().join(name);
        std::fs::write(&path, contents).expect("the file is written");
        let file =
            UserFile::from_a_file_the_user_picked_dropped_or_pasted(path.clone(), "text/plain")
                .expect("a path");
        let attachment = self
            .attachments
            .authorize(WINDOW, &[file])
            .expect("it can be attached")
            .remove(0);

        (path, attachment)
    }

    /// Lets the worker run for a while, then stops it.
    pub async fn run_for(&self, duration: Duration) {
        let stop = CancellationToken::new();
        let worker = self.scheduled.run(&*self.server, &*self.server, &stop);
        let end = async {
            sleep(duration).await;
            stop.cancel();
        };
        tokio::join!(worker, end);
    }

    pub async fn status(&self) -> Option<(String, Option<String>)> {
        self.db
            .read("Could not check", |connection| {
                connection
                    .prepare("SELECT status, attention_reason FROM scheduled_messages")?
                    .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                    .next()
                    .transpose()
            })
            .await
            .expect("the status is read")
    }
}

/// Answers sends and lookups as told and says yes to the rest.
pub struct Server {
    state: Mutex<State>,
    time: Arc<Time>,
}

#[derive(Default)]
struct State {
    answers: VecDeque<Result<(), DeliveryFailure>>,
    every_answer: Option<DeliveryFailure>,
    is_offline: bool,
    lookups: VecDeque<SentLookup>,
    looked_for: Vec<(i64, String)>,
    outcomes: Vec<OutcomeKind>,
    sent: Vec<(i64, NewMail)>,
    takes: Duration,
}

impl Server {
    pub fn answer(&self, answer: Result<(), DeliveryFailure>) {
        self.state().answers.push_back(answer);
    }

    pub fn always_fail(&self, failure: DeliveryFailure) {
        self.state().every_answer = Some(failure);
    }

    pub fn find(&self, lookup: SentLookup) {
        self.state().lookups.push_back(lookup);
    }

    pub fn set_offline(&self, is_offline: bool) {
        self.state().is_offline = is_offline;
    }

    pub fn take(&self, duration: Duration) {
        self.state().takes = duration;
    }

    pub fn sent(&self) -> Vec<NewMail> {
        self.state()
            .sent
            .iter()
            .map(|(_, mail)| mail.clone())
            .collect()
    }

    /// When messages were handed over, in minutes after the start.
    pub fn sent_at(&self) -> Vec<i64> {
        self.state()
            .sent
            .iter()
            .map(|(at, _)| (at - NOW) / MINUTE)
            .collect()
    }

    pub fn looked_for(&self) -> Vec<(i64, String)> {
        self.state().looked_for.clone()
    }

    pub fn outcomes(&self) -> Vec<OutcomeKind> {
        self.state().outcomes.clone()
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().expect("no panic")
    }
}

impl ScheduledDelivery for Server {
    fn is_online(&self) -> bool {
        !self.state().is_offline
    }

    fn send(&self, mail: NewMail) -> Fut<'_, Result<(), DeliveryFailure>> {
        Box::pin(async move {
            let (takes, answer) = {
                let mut state = self.state();
                state.sent.push((self.time.now(), mail));
                let answer = match state.every_answer {
                    Some(failure) => Err(failure),
                    None => state.answers.pop_front().unwrap_or(Ok(())),
                };

                (state.takes, answer)
            };
            sleep(takes).await;

            answer
        })
    }

    fn find_sent<'a>(&'a self, _: &'a AccountId, rfc_message_id: &'a str) -> Fut<'a, SentLookup> {
        Box::pin(async move {
            let mut state = self.state();
            let at = self.time.now();
            state.looked_for.push((at, rfc_message_id.to_owned()));

            state.lookups.pop_front().unwrap_or(SentLookup::Missing)
        })
    }
}

impl OutcomePresenter for Server {
    fn present(&self, _: &ScheduledKey, kind: OutcomeKind) -> bool {
        self.state().outcomes.push(kind);

        true
    }
}
