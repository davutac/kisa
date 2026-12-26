//! One random sequence after another: what Kisa does between the other clients' changes, and what
//! is checked after each step.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use kisa_mail::MailError;
use kisa_mail::ids::{LabelId, SystemLabel, ThreadId, Uid};
use kisa_mail::labels::{create_label, delete_label, rename_label};
use kisa_mail::mutations::{Applied, ThreadAction};
use kisa_mail::store::{DialectKind, UserLabel};
use kisa_mail::sync::{
    DriftMemory, FlagReread, MailboxSync, sync_account, sync_mailbox, to_imap_mailbox,
};

use super::compare::{Copies, against_server, cached_copies, server_copies};
use super::world::{Op, Random, World};
use super::{Profile, is_expected};
use crate::support::harness::{Account, account_id, carry_out, ending, messages_of};

/// Sequences per server, and what happens in each.
const SEEDS: u64 = 20;
const STEPS: usize = 40;

#[derive(Default)]
pub struct Findings {
    pub counts: BTreeMap<&'static str, usize>,
    pub problems: Vec<String>,
}

/// What happened in a sequence, for a failure to list. Shared with the hooks that disturb it.
#[derive(Clone, Default)]
struct Journal {
    counts: Arc<Mutex<BTreeMap<&'static str, usize>>>,
    steps: Arc<Mutex<Vec<String>>>,
}

impl Journal {
    fn step(&self, step: String) {
        self.steps.lock().expect("no panic holds it").push(step);
    }

    fn count(&self, what: &'static str) {
        let mut counts = self.counts.lock().expect("no panic holds it");
        *counts.entry(what).or_default() += 1;
    }
}

enum Action {
    CreateLabel(String),
    DeleteLabel(UserLabel),
    OnThread(ThreadId, ThreadAction),
    RenameLabel(UserLabel, String),
}

struct Sequence {
    account: Account,
    /// Kept from pass to pass when the drift repair is on.
    drift: Option<DriftMemory>,
    journal: Journal,
    name: String,
    problems: Vec<String>,
    random: Random,
    world: World,
}

/// Every sequence for one server.
pub async fn explore(profile: Profile, repair: bool) -> Findings {
    let mut found = Findings::default();

    for seed in 1..=SEEDS {
        let account = (profile.account)();
        let random = Random::new(seed);
        let mut sequence = Sequence {
            world: World::new(account.dialect, random.clone()),
            account,
            drift: repair.then(DriftMemory::default),
            journal: Journal::default(),
            name: format!("{}, seed {seed}", profile.name),
            problems: Vec::new(),
            random,
        };
        sequence.run().await;
        found.problems.append(&mut sequence.problems);

        for (what, count) in &*sequence.journal.counts.lock().expect("no panic holds it") {
            *found.counts.entry(what).or_default() += count;
        }
    }

    found
}

fn threads_named(copies: &Copies, thread: &ThreadId) -> Copies {
    copies
        .iter()
        .filter(|(_, copy)| copy.thread == thread.as_str())
        .map(|(place, copy)| (place.clone(), copy.clone()))
        .collect()
}

impl Sequence {
    /// Records differences; returns whether there were any.
    fn report(&mut self, lines: &[String]) -> bool {
        if !lines.is_empty() {
            let steps = self.journal.steps.lock().expect("no panic holds it");
            self.problems.push(format!(
                "{}, after step {}\n  {}\n  steps:\n  {}",
                self.name,
                steps.len(),
                lines.join("\n  "),
                steps.join("\n  ")
            ));
        }

        !lines.is_empty()
    }

    fn note_ending<T>(&mut self, ended: &Result<T, MailError>) {
        if !is_expected(ended) {
            self.report(&["it ended in a way no server explains".to_owned()]);
        }
    }

    async fn run(&mut self) {
        for _ in 0..3 + self.random.below(8) {
            let server = self.account.server.clone();
            self.world.arrive(&server).apply(&server);
        }

        if self.checked_pass().await {
            return;
        }

        for step in 0..STEPS {
            match self.random.below(10) {
                0..4 => {
                    let server = self.account.server.clone();
                    let change = self.world.external(&server);
                    self.journal.step(change.describe.clone());
                    change.apply(&server);
                }
                4..8 => self.act().await,
                _ => self.refresh().await,
            }

            let then = if step == STEPS - 1 {
                0
            } else {
                self.random.below(20)
            };

            match then {
                0..6 => {
                    if self.checked_pass().await {
                        return;
                    }
                }
                6..8 => self.changing_pass().await,
                8 => self.cut_short_pass().await,
                _ => {}
            }
        }
    }

    /// A background pass with the walks that follow it, each to its end.
    async fn full_pass(&mut self) -> Result<(), MailError> {
        let mut scope = self.account.scope();
        scope.drift = self.drift.as_mut();
        sync_account(&mut scope).await?;
        self.account.walk().await?;
        self.account.relabel_fully().await?;

        Ok(())
    }

    /// An undisturbed pass, after which the cache must be the server's mail. Returns whether it
    /// was not, which ends the sequence.
    async fn checked_pass(&mut self) -> bool {
        self.journal.step("pass".to_owned());
        let ended = self.full_pass().await;

        if ended.is_err() {
            let how = format!("an undisturbed pass ended with {}", ending(&ended));

            return self.report(&[how]);
        }

        self.journal.count("passes checked");
        let differences = against_server(&self.account);

        self.report(&differences)
    }

    /// A pass that other clients change mail under.
    async fn changing_pass(&mut self) {
        self.journal.step("pass, changing".to_owned());
        let (journal, random, world) = (
            self.journal.clone(),
            self.random.clone(),
            self.world.clone(),
        );
        self.account.server.on_read(move |server, _| {
            if random.below(4) == 0 {
                let change = world.external(server);
                journal.step(format!("  during it, {}", change.describe));
                change.apply(server);
            }
        });
        self.disturbed_pass().await;
        self.journal.count("passes changing");
    }

    async fn cut_short_pass(&mut self) {
        self.journal.step("pass, cut short".to_owned());
        let random = self.random.clone();
        self.account
            .server
            .drop_fetch(move |_, _| random.below(3) == 0);
        self.disturbed_pass().await;
        self.journal.count("passes cut short");
    }

    async fn disturbed_pass(&mut self) {
        let ended = self.full_pass().await;
        self.account.server.clear_hooks();
        self.journal.step(format!("  -> {}", ending(&ended)));
        self.note_ending(&ended);
    }

    /// One mailbox brought up to date, as a report from the server causes.
    async fn refresh(&mut self) {
        let mut records = self.account.store.mailboxes(&account_id());
        records.retain(|record| record.synced);

        let Some(record) = self.random.pick(records) else {
            return;
        };
        let options = MailboxSync {
            reread_flags: FlagReread::Newest,
            ..MailboxSync::default()
        };
        let ended = sync_mailbox(
            &mut self.account.scope(),
            &to_imap_mailbox(&record),
            Some(&record),
            options,
        )
        .await;
        let step = format!("Kisa: refresh {} -> {}", record.path, ending(&ended));
        self.journal.step(step);
        self.note_ending(&ended);
    }

    /// Something a user does next: mostly to a conversation, sometimes to a label.
    fn choose_action(&self) -> Option<Action> {
        let labels = self.account.store.user_labels(&account_id());
        let label = self.random.pick(labels.clone());

        match (self.random.below(12), label) {
            (0, _) => Some(Action::CreateLabel(format!("Made {}", self.world.serial()))),
            (1, Some(label)) => {
                let name = format!("Named {}", self.world.serial());
                Some(Action::RenameLabel(label, name))
            }
            (2, Some(label)) => Some(Action::DeleteLabel(label)),
            _ => {
                let thread = self.random.pick(self.account.threads())?;
                let action = self.random.pick(thread_actions(labels))?;
                Some(Action::OnThread(thread, action))
            }
        }
    }

    /// Whether an action is a flag or label store, which reads its copies back, and not a move or
    /// copy, which reads whole mailboxes.
    fn is_store(&self, action: &ThreadAction) -> bool {
        match action {
            ThreadAction::SetRead { .. } => true,
            ThreadAction::SetLabel { label_id, .. } => {
                self.account.dialect == DialectKind::Gmail || *label_id == SystemLabel::Starred
            }
            _ => false,
        }
    }

    async fn act(&mut self) {
        let Some(action) = self.choose_action() else {
            self.journal
                .step("Kisa: nothing cached to act on".to_owned());

            return;
        };
        let before = cached_copies(&self.account);
        let acted_on: Vec<(String, Uid)> = match &action {
            Action::OnThread(thread, _) => threads_named(&before, thread).into_keys().collect(),
            _ => Vec::new(),
        };
        let disturbance = self.disturb(acted_on);
        let mut scope = self.account.scope();
        let mut is_waiting = false;

        let (describe, ended) = match &action {
            Action::CreateLabel(name) => (
                format!("create label {name}"),
                create_label(&mut scope, name).await.map(drop),
            ),
            Action::RenameLabel(label, name) => (
                format!("rename label {} to {name}", label.name),
                rename_label(&mut scope, &label.id, name).await.map(drop),
            ),
            Action::DeleteLabel(label) => (
                format!("delete label {}", label.name),
                delete_label(&mut scope, &label.id).await.map(drop),
            ),
            Action::OnThread(thread, action) => {
                let threads = std::slice::from_ref(thread);
                let messages = messages_of(&scope, threads)
                    .await
                    .expect("the cache is read");
                let ended = carry_out(&mut scope, &messages, action).await;
                is_waiting = matches!(ended, Ok(Applied::NotFoundYet(_)));

                (
                    format!("{action:?} on {}", thread.as_str()),
                    ended.map(drop),
                )
            }
        };

        self.account.server.clear_hooks();
        let disturbance = disturbance.lock().expect("no panic holds it").clone();
        self.journal.step(format!(
            "Kisa: {describe}{disturbance} -> {}",
            if is_waiting {
                "waits for sync"
            } else {
                ending(&ended)
            }
        ));
        self.note_ending(&ended);

        if ended.is_err() || is_waiting {
            return;
        }

        self.journal.count("actions done");

        if let Action::OnThread(thread, action) = &action
            && self.is_store(action)
        {
            self.check_store(thread, &before);
        }
    }

    /// What a flag or label change cached, against the server: the conversation's copies whose
    /// cached row is new or changed since `before`. A copy the server no longer has is left out: a
    /// pass finds that.
    fn check_store(&mut self, thread: &ThreadId, before: &Copies) {
        let server = server_copies(&self.account);
        let written: Vec<_> = threads_named(&cached_copies(&self.account), thread)
            .into_iter()
            .filter(|(place, copy)| before.get(place) != Some(copy) && server.contains_key(place))
            .collect();

        if !written.is_empty() {
            self.journal.count("flag and label changes compared");
        }

        let differences: Vec<String> = written
            .iter()
            .filter(|(place, copy)| server.get(place) != Some(copy))
            .map(|(place, copy)| {
                format!(
                    "an action cached {place:?}\n    as {copy:?}\n    not {:?}",
                    server.get(place)
                )
            })
            .collect();
        self.report(&differences);
    }

    /// Arranges what goes wrong during the next action, if anything. The returned text says what
    /// did.
    fn disturb(&self, acted_on: Vec<(String, Uid)>) -> Arc<Mutex<String>> {
        let disturbance = Arc::new(Mutex::new(String::new()));
        let (journal, said) = (self.journal.clone(), Arc::clone(&disturbance));
        let note = move |what: &'static str, text: String| {
            journal.count(what);
            *said.lock().expect("no panic holds it") = text;
        };
        let server = &self.account.server;
        let meanwhile = || -> Op { self.world.meanwhile(server, &acted_on) };

        match self.random.below(10) {
            2..5 => {
                let change = meanwhile();
                server.before_next_command(move |server| {
                    note(
                        "changes landing mid-action",
                        format!(", while {}", change.describe),
                    );
                    change.apply(server);
                });
            }
            5..7 => {
                let mut note = Some(note);
                server.lose_answer(move |_, _| {
                    note.take()
                        .map(|note| note("answers lost", ", and the answer is lost".to_owned()))
                        .is_some()
                });
            }
            7..9 => {
                // After the command and before Kisa reads what it left.
                let change = meanwhile();
                server.on_next_read(move |server| {
                    note(
                        "changes landing on an action's read",
                        format!(", and before it is read back {}", change.describe),
                    );
                    change.apply(server);
                });
            }
            9 => {
                let mut note = Some(note);
                server.drop_fetch(move |_, _| {
                    note.take()
                        .map(|note| {
                            note(
                                "reads dropped mid-action",
                                ", and the read after it is dropped".to_owned(),
                            );
                        })
                        .is_some()
                });
            }
            _ => {}
        }

        disturbance
    }
}

fn thread_actions(labels: Vec<UserLabel>) -> Vec<ThreadAction> {
    let system = [SystemLabel::Starred, SystemLabel::Inbox].map(LabelId::from);
    let mut actions = vec![
        ThreadAction::SetRead { read: true },
        ThreadAction::SetRead { read: false },
        ThreadAction::Trash,
        ThreadAction::MoveToSpam,
        ThreadAction::MoveToInbox,
        ThreadAction::DeleteForever,
    ];

    for label_id in system
        .into_iter()
        .chain(labels.into_iter().map(|label| label.id))
    {
        for applied in [true, false] {
            actions.push(ThreadAction::SetLabel {
                label_id: label_id.clone(),
                applied,
            });
        }
    }

    actions
}
