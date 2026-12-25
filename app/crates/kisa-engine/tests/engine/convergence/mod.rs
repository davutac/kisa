//! Two accounts that hold different mail under the same ids, with everything that can go wrong
//! between them and their servers. Each run is a seeded random sequence: other clients change the
//! servers, the user acts on conversations and labels, actions lose the server's answer, are cut
//! off halfway or outlive whoever asked for them, passes fail, Kisa is quit in the middle of its work and started
//! again, and an account is disconnected and connected.
//!
//! The claim: once nothing disturbs it and the engine has caught up, each cache holds exactly what
//! its server holds, no mail of one account is in the other, and what the UI was last told of each
//! conversation is what the cache has.
//!
//! The seed fixes what happens, not how the tasks take turns: some of the store's work runs on
//! other threads. A failure lists its steps.

mod compare;
mod elsewhere;

use std::collections::BTreeMap;
use std::time::Duration;

use kisa_contracts::{
    AccountId, BulkOperation, BulkRequest, LabelId, LabelUpdate, NewLabel, ThreadKey,
    ThreadLoadRequest,
};
use kisa_demo::MemoryServer;
use kisa_demo::server::{Command, Failure};
use kisa_engine::{Engine, EngineError, SyncSource};
use kisa_mail::ids::SystemLabel;
use kisa_mail::store::DialectKind;

use crate::support::mail::{folders, gmail, live_folders, live_gmail};
use crate::support::{World, account};
use compare::Ui;
use elsewhere::{Elsewhere, Random};

const SEEDS: u64 = 20;
const STEPS: usize = 40;

type Connect = fn(&AccountId) -> (MemoryServer, DialectKind);

/// The least the sequences must have done for their result to count. Without this they could pass
/// because every action was refused.
const LEAST_DONE: [(&str, usize); 9] = [
    ("actions abandoned", 10),
    ("actions done", 100),
    ("actions failed", 10),
    ("changes elsewhere", 100),
    ("checks", 40),
    ("disconnects", 3),
    ("restarts", 10),
    ("servers changed under an action", 10),
    ("syncs disturbed", 10),
];

#[derive(Default)]
struct Journal {
    counts: BTreeMap<&'static str, usize>,
    steps: Vec<String>,
}

impl Journal {
    fn note(&mut self, what: &'static str, step: String) {
        *self.counts.entry(what).or_default() += 1;
        self.steps.push(step);
    }
}

/// Something a user does, on the conversation or label it names.
#[derive(Clone, Debug)]
enum Action {
    Bulk(BulkOperation, Vec<ThreadKey>),
    CreateLabel(NewLabel),
    DeleteLabel(AccountId, LabelId),
    Open(ThreadKey),
    RenameLabel(LabelUpdate),
}

impl Action {
    /// The first it acts on.
    fn account_id(&self) -> &AccountId {
        match self {
            Self::Bulk(_, threads) => &threads[0].account_id,
            Self::CreateLabel(label) => &label.account_id,
            Self::DeleteLabel(account_id, _) => account_id,
            Self::Open(key) => &key.account_id,
            Self::RenameLabel(update) => &update.account_id,
        }
    }

    async fn run(self, engine: Engine) -> Result<(), EngineError> {
        match self {
            Self::Bulk(operation, threads) => {
                let result = engine
                    .bulk_mutate_threads(BulkRequest {
                        is_undo: false,
                        operation,
                        threads,
                    })
                    .await?;

                // The answer names what did not change, which is all it says of why.
                if result.failed.is_empty() {
                    Ok(())
                } else {
                    Err(EngineError::Unforeseen)
                }
            }
            Self::CreateLabel(label) => engine.create_label(label).await.map(drop),
            Self::DeleteLabel(account_id, label_id) => {
                engine.delete_label(&account_id, label_id).await
            }
            Self::Open(key) => engine
                .load_thread(ThreadLoadRequest {
                    key,
                    cached_only: false,
                })
                .await
                .map(drop),
            Self::RenameLabel(update) => engine.update_label(update).await.map(drop),
        }
    }
}

struct Sequence {
    accounts: [(AccountId, Elsewhere); 2],
    journal: Journal,
    random: Random,
    ui: Ui,
    world: World,
}

async fn explore(connect: [Connect; 2]) {
    let mut counts: BTreeMap<&'static str, usize> = BTreeMap::new();

    for seed in 1..=SEEDS {
        let ids = [account("a@example.com"), account("b@example.com")];
        let servers = [connect[0](&ids[0]), connect[1](&ids[1])];
        let random = Random::new(seed);
        // Each counts its mail from one, so ids collide.
        let accounts = [0, 1].map(|index| {
            let dialect = servers[index].1;

            (ids[index].clone(), Elsewhere::new(dialect, random.clone()))
        });
        let mut sequence = Sequence {
            accounts,
            journal: Journal::default(),
            random,
            ui: Ui::default(),
            world: World::new(servers),
        };

        if let Err(problem) = sequence.run().await {
            panic!(
                "seed {seed}: {problem}\n  steps:\n  {}",
                sequence.journal.steps.join("\n  ")
            );
        }

        for (what, count) in sequence.journal.counts {
            *counts.entry(what).or_default() += count;
        }
    }

    for (what, least) in LEAST_DONE {
        let count = counts.get(what).copied().unwrap_or_default();
        assert!(count >= least, "{what}: only {count} times");
    }
}

impl Sequence {
    async fn run(&mut self) -> Result<(), String> {
        for (account_id, elsewhere) in &self.accounts {
            for _ in 0..6 {
                elsewhere.arrive(self.world.server(account_id));
            }
        }
        self.world.engine.start().await;
        self.check().await?;

        for _ in 0..STEPS {
            match self.random.below(16) {
                0..5 => self.change_elsewhere(),
                5..12 => self.act().await,
                12..14 => self.disturb_a_sync(),
                14 => self.restart().await,
                _ => self.disconnect().await,
            }
            self.turns(80).await;

            if self.random.below(6) == 0 {
                self.check().await?;
            }
        }

        self.check().await
    }

    /// Lets everything run on for a while, up to this many turns.
    async fn turns(&self, most: usize) {
        for _ in 0..self.random.below(most) {
            tokio::task::yield_now().await;
        }
    }

    async fn check(&mut self) -> Result<(), String> {
        for (account_id, _) in &self.accounts {
            self.world.server(account_id).clear_hooks();
        }
        self.world.catch_up().await;
        self.journal.note("checks", "check".to_owned());

        let mut differences = Vec::new();

        for (account_id, elsewhere) in &self.accounts {
            differences.extend(self.ui.differences(&self.world, account_id).await);
            differences.extend(compare::with_server(
                &self.world,
                account_id,
                elsewhere.dialect(),
            ));
        }

        if differences.is_empty() {
            Ok(())
        } else {
            Err(differences.join("\n  "))
        }
    }

    fn some_account(&self) -> &(AccountId, Elsewhere) {
        &self.accounts[self.random.below(2)]
    }

    fn change_elsewhere(&mut self) {
        let (account_id, elsewhere) = self.some_account();
        let changed = elsewhere.change(self.world.server(account_id));
        let step = format!("{account_id}: elsewhere, {changed}");
        self.journal.note("changes elsewhere", step);
    }

    /// Asks for a sync and lets one of its commands fail.
    fn disturb_a_sync(&mut self) {
        let account_id = &self.some_account().0;
        let failure = self.some_failure();
        let mut before = self.random.below(12);
        self.world.server(account_id).fail_commands(move |_| {
            let is_it = before == 0;
            before = before.wrapping_sub(1);

            is_it.then_some(failure)
        });
        self.world
            .engine
            .request_sync(Some(account_id), SyncSource::User);
        let step = format!("{account_id}: a sync meets {failure:?}");
        self.journal.note("syncs disturbed", step);
    }

    fn some_failure(&self) -> Failure {
        match self.random.below(6) {
            0..2 => Failure::Dropped,
            2..5 => Failure::AnswerLost,
            _ => Failure::Throttled {
                retry_after: Some(Duration::from_secs(20)),
            },
        }
    }

    async fn restart(&mut self) {
        self.world.reopen().await;
        self.ui = Ui::open(&self.world, self.accounts.iter().map(|(id, _)| id)).await;
        self.world.engine.start().await;
        self.journal.note("restarts", "restart".to_owned());
    }

    async fn disconnect(&mut self) {
        let account_id = self.some_account().0.clone();
        let suspended = self.world.engine.suspend_account(&account_id).await;
        suspended
            .forget_mail()
            .await
            .expect("the store takes the deletion");
        self.ui.drop_account(&self.world, &account_id);
        drop(suspended);
        self.world.engine.account_connected(&account_id);
        let step = format!("{account_id}: disconnected and connected again");
        self.journal.note("disconnects", step);
    }

    async fn act(&mut self) {
        let Some(action) = self.choose_action().await else {
            return;
        };
        let (account_id, elsewhere) = self
            .accounts
            .iter()
            .find(|(account_id, _)| account_id == action.account_id())
            .expect("the action is on a connected account")
            .clone();
        let server = self.world.server(&account_id);
        let mut disturbance = "";
        let mut is_abandoned = false;

        match self.random.below(8) {
            0..2 => {
                disturbance = ", which another client races";
                server.on_next(Command::is_change, move |server| {
                    elsewhere.change(server);
                });
            }
            2..4 => {
                disturbance = ", whose answer is lost or refused";
                let failure = match self.random.below(4) {
                    0 => Failure::Refused,
                    _ => self.some_failure(),
                };
                server.fail_next(Command::is_change, failure);
            }
            4 => {
                disturbance = ", whose read after it is dropped";
                server.fail_next(Command::is_read, Failure::Dropped);
            }
            5 => is_abandoned = true,
            _ => {}
        }

        let running = tokio::spawn(action.clone().run(self.world.engine.clone()));

        if is_abandoned {
            // Once it has got to one of its commands, which the server may still carry out.
            let action = running.abort_handle();
            let mut before = self.random.below(6);
            server.on_command(move |_, _| {
                if before == 0 {
                    action.abort();
                }

                before = before.saturating_sub(1);
            });
        }

        let (what, ended) = match running.await {
            Ok(Ok(())) => ("actions done", "done"),
            Ok(Err(_)) => ("actions failed", "failed"),
            Err(ended) if ended.is_cancelled() => ("actions abandoned", "abandoned"),
            Err(_) => panic!("an action panicked"),
        };

        if disturbance.contains("races") {
            self.journal
                .note("servers changed under an action", String::new());
        }
        self.journal
            .note(what, format!("user: {action:?}{disturbance}: {ended}"));
    }

    /// Mostly something on one conversation, or on a few across both accounts.
    async fn choose_action(&self) -> Option<Action> {
        let account_id = self.some_account().0.clone();
        let labels = self
            .world
            .engine
            .list_labels(&account_id)
            .await
            .expect("the cache answers")
            .labels;
        let own: Vec<LabelId> = labels
            .into_iter()
            .filter(|label| label.kind == kisa_contracts::LabelKind::User)
            .map(|label| label.id)
            .collect();
        let label = self.random.pick(own.clone());
        let name = format!("Named {}", self.random.below(1_000_000));

        match (self.random.below(14), label) {
            (0, _) => {
                return Some(Action::CreateLabel(NewLabel {
                    account_id,
                    color: None,
                    name,
                }));
            }
            (1, Some(label_id)) => {
                return Some(Action::RenameLabel(LabelUpdate {
                    account_id,
                    color: None,
                    label_id,
                    name,
                }));
            }
            (2, Some(label_id)) => return Some(Action::DeleteLabel(account_id, label_id)),
            _ => {}
        }

        let threads: Vec<ThreadKey> = self
            .accounts
            .iter()
            .flat_map(|(id, _)| compare::cached_threads(&self.world, id))
            .collect();
        let first = self.random.pick(threads.clone())?;

        if self.random.below(6) == 0 {
            return Some(Action::Open(first));
        }

        let operation = self.random.pick(operations(own)).expect("there are some");
        let mut chosen = vec![first];

        for _ in 0..self.random.below(3) {
            chosen.extend(self.random.pick(threads.clone()));
        }

        Some(Action::Bulk(operation, chosen))
    }
}

fn operations(labels: Vec<LabelId>) -> Vec<BulkOperation> {
    let system = [SystemLabel::Starred, SystemLabel::Inbox].map(LabelId::from);
    let mut operations = vec![
        BulkOperation::SetReadState { is_unread: true },
        BulkOperation::SetReadState { is_unread: false },
        BulkOperation::Trash,
        BulkOperation::MoveToSpam,
        BulkOperation::MoveToInbox,
        BulkOperation::DeleteForever,
    ];

    for label_id in system.into_iter().chain(labels) {
        for applied in [true, false] {
            operations.push(BulkOperation::SetLabel {
                applied,
                label_id: label_id.clone(),
            });
        }
    }

    operations
}

#[tokio::test(start_paused = true)]
async fn two_gmail_accounts_end_as_their_servers_are() {
    explore([gmail, gmail]).await;
}

#[tokio::test(start_paused = true)]
async fn two_accounts_with_folders_end_as_their_servers_are() {
    explore([folders, folders]).await;
}

/// Servers that are waited on, so their changes are read while the user acts.
#[tokio::test(start_paused = true)]
async fn two_gmail_accounts_that_report_changes_end_as_their_servers_are() {
    explore([live_gmail, live_gmail]).await;
}

#[tokio::test(start_paused = true)]
async fn two_accounts_with_folders_that_report_changes_end_as_their_servers_are() {
    explore([live_folders, live_folders]).await;
}
