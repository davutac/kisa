//! What other clients do to the server. Every choice comes from the sequence's random numbers.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use kisa_mail::ids::{MailboxRole, Uid};
use kisa_mail::session::{FetchFields, FetchedMessage, ImapMailbox};
use kisa_mail::store::DialectKind;

use crate::support::fake_server::FakeImapServer;
use crate::support::harness::{
    ALL_MAIL, generic_message, generic_reply, gmail_message, with_flags, with_labels,
};

/// Numbers the seed fixes, one sequence shared by everything that chooses.
#[derive(Clone)]
pub struct Random(Arc<AtomicU64>);

impl Random {
    pub fn new(seed: u64) -> Self {
        Self(Arc::new(AtomicU64::new(seed)))
    }

    /// The next number, below `bound`.
    pub fn below(&self, bound: usize) -> usize {
        let next = self.0.load(Ordering::Relaxed) * 48_271 % 2_147_483_647;
        self.0.store(next, Ordering::Relaxed);

        usize::try_from(next).expect("it fits") % bound
    }

    pub fn pick<T>(&self, mut items: Vec<T>) -> Option<T> {
        let index = self.below(items.len().max(1));

        (index < items.len()).then(|| items.swap_remove(index))
    }
}

/// One change, described before it is made so a failure can list it.
pub struct Op {
    apply: Box<dyn FnOnce(&FakeImapServer) + Send>,
    pub describe: String,
}

impl Op {
    fn new(describe: String, apply: impl FnOnce(&FakeImapServer) + Send + 'static) -> Self {
        Self {
            apply: Box::new(apply),
            describe,
        }
    }

    pub fn apply(self, server: &FakeImapServer) {
        (self.apply)(server);
    }
}

struct Held {
    message: FetchedMessage,
    path: String,
}

#[derive(Clone)]
pub struct World {
    dialect: DialectKind,
    made: Arc<AtomicU32>,
    random: Random,
}

fn mailboxes(server: &FakeImapServer) -> Vec<ImapMailbox> {
    server
        .snapshot(&FetchFields::default())
        .into_iter()
        .map(|held| held.mailbox)
        .collect()
}

fn toggled(items: &[String], item: &str) -> Vec<String> {
    let mut next = items.to_vec();

    if items.iter().any(|other| other == item) {
        next.retain(|other| other != item);
    } else {
        next.push(item.to_owned());
    }

    next
}

fn as_strs(items: &[String]) -> Vec<&str> {
    items.iter().map(String::as_str).collect()
}

impl World {
    pub fn new(dialect: DialectKind, random: Random) -> Self {
        Self {
            dialect,
            made: Arc::default(),
            random,
        }
    }

    /// A number no other thing in the sequence has.
    pub fn serial(&self) -> u32 {
        self.made.fetch_add(1, Ordering::Relaxed) + 1
    }

    fn is_gmail(&self) -> bool {
        self.dialect == DialectKind::Gmail
    }

    /// The mailboxes mail lives in, as the dialect reads them.
    fn stores(&self, server: &FakeImapServer) -> Vec<String> {
        self.dialect
            .synced_mailboxes(&mailboxes(server))
            .into_iter()
            .map(|mailbox| mailbox.path.clone())
            .collect()
    }

    fn folders(&self, server: &FakeImapServer) -> Vec<String> {
        self.dialect
            .user_labels(&mailboxes(server))
            .into_iter()
            .map(|label| label.path)
            .collect()
    }

    fn copies(&self, server: &FakeImapServer) -> Vec<Held> {
        let stores = self.stores(server);
        let fields = FetchFields {
            flags: true,
            gmail: true,
            ..FetchFields::default()
        };

        server
            .snapshot(&fields)
            .into_iter()
            .filter(|held| stores.contains(&held.mailbox.path))
            .flat_map(|held| {
                let path = held.mailbox.path;

                held.messages.into_iter().map(move |message| Held {
                    message,
                    path: path.clone(),
                })
            })
            .collect()
    }

    fn some_flags(&self) -> Vec<&'static str> {
        let mut flags = Vec::new();

        for (flag, one_in) in [("\\Seen", 2), ("\\Flagged", 4)] {
            if self.random.below(one_in) == 0 {
                flags.push(flag);
            }
        }

        flags
    }

    pub fn arrive(&self, server: &FakeImapServer) -> Op {
        if self.is_gmail() {
            self.arrive_in_gmail(server)
        } else {
            self.arrive_in_folder(server)
        }
    }

    fn arrive_in_gmail(&self, server: &FakeImapServer) -> Op {
        let serial = self.serial();
        let id = 1000 + serial;
        let thread = 500 + self.random.below(serial.div_ceil(2) as usize);
        let spam = mailboxes(server)
            .into_iter()
            .find(|mailbox| mailbox.role == MailboxRole::Junk)
            .map(|mailbox| mailbox.path);
        let path = spam
            .filter(|_| self.random.below(8) == 0)
            .unwrap_or_else(|| ALL_MAIL.to_owned());
        let mut labels = Vec::new();

        if path == ALL_MAIL {
            if self.random.below(4) != 0 {
                labels.push("\\Inbox".to_owned());
            }

            for label in std::iter::once("\\Important".to_owned()).chain(self.folders(server)) {
                if self.random.below(4) == 0 {
                    labels.push(label);
                }
            }
        }

        let message = gmail_message(&id.to_string(), &thread.to_string());
        let message = with_flags(message, &self.some_flags());
        let message = with_labels(message, &as_strs(&labels));

        Op::new(
            format!("elsewhere: mail {id} of {thread} arrives in {path} labelled {labels:?}"),
            move |server| {
                server.deliver(&path, message);
            },
        )
    }

    fn arrive_in_folder(&self, server: &FakeImapServer) -> Op {
        let id = self.serial();
        let mut paths = vec!["INBOX".to_owned(); 3];
        paths.extend(self.stores(server));
        let path = self.random.pick(paths).expect("there is an Inbox");
        let parent =
            (id > 1 && self.random.below(3) == 0).then(|| 1 + self.random.below(id as usize - 1));
        let message = match parent {
            Some(parent) => generic_reply(&format!("m{id}"), &format!("m{parent}")),
            None => generic_message(&format!("m{id}")),
        };
        let message = with_flags(message, &self.some_flags());

        Op::new(
            format!("elsewhere: mail m{id} arrives in {path}, a reply to {parent:?}"),
            move |server| {
                if server.has_mailbox(&path) {
                    server.deliver(&path, message);
                }
            },
        )
    }

    /// What another client can do to one copy.
    fn changes_to(&self, server: &FakeImapServer, held: Held) -> Vec<Op> {
        let Held { message, path } = held;
        let uid = message.uid;
        let mut elsewhere = self.stores(server);
        elsewhere.retain(|other| *other != path);
        let destination = self.random.pick(elsewhere);
        let flag = ["\\Seen", "\\Flagged"][self.random.below(2)];
        let mut labels = vec!["\\Inbox".to_owned(), "\\Important".to_owned()];
        labels.extend(self.folders(server));
        let label = self.random.pick(labels).expect("there are system labels");

        let flags = toggled(&message.flags, flag);
        let from = path.clone();
        let mut ops = vec![Op::new(
            format!("elsewhere: {flag} toggled on {path} #{uid}"),
            move |server| {
                if server.has_mailbox(&from) {
                    server.set_flags(&from, uid, &as_strs(&flags));
                }
            },
        )];

        if let Some(to) = destination {
            let (from, into) = (path.clone(), to.clone());
            ops.push(Op::new(
                format!("elsewhere: {path} #{uid} moved to {to}"),
                move |server| {
                    if server.holds(&from, uid) && server.has_mailbox(&into) {
                        server.move_copy(&from, uid, &into);
                    }
                },
            ));

            if !self.is_gmail() {
                let from = path.clone();
                ops.push(Op::new(
                    format!("elsewhere: {path} #{uid} copied to {to}"),
                    move |server| {
                        if server.holds(&from, uid) && server.has_mailbox(&to) {
                            server.copy(&from, uid, &to);
                        }
                    },
                ));
            }
        }

        // Gmail keeps a message in All Mail until it is trashed.
        if !self.is_gmail() || path != ALL_MAIL {
            let from = path.clone();
            ops.push(Op::new(
                format!("elsewhere: {path} #{uid} deleted for good"),
                move |server| {
                    if server.has_mailbox(&from) {
                        server.expunge(&from, uid);
                    }
                },
            ));
        }

        if self.is_gmail() && path == ALL_MAIL {
            let labels = toggled(&message.gmail_labels.unwrap_or_default(), &label);
            ops.push(Op::new(
                format!("elsewhere: label {label} toggled on {path} #{uid}"),
                move |server| server.set_gmail_labels(&path, uid, &as_strs(&labels)),
            ));
        }

        ops
    }

    /// A label or folder made, renamed or deleted in another client.
    fn folder_change(&self, server: &FakeImapServer) -> Op {
        let kind = if self.is_gmail() { "Label" } else { "Folder" };
        let name = format!("{kind} {}", self.serial());
        let existing = self.random.pick(self.folders(server));
        let created = name.clone();
        let mut ops = vec![Op::new(
            format!("elsewhere: {name} created"),
            move |server| server.add_mailbox(&created),
        )];

        if let Some(existing) = existing {
            let gone = existing.clone();
            ops.push(Op::new(
                format!("elsewhere: {existing} deleted"),
                move |server| {
                    if server.has_mailbox(&gone) {
                        server.remove_mailbox(&gone);
                    }
                },
            ));
            ops.push(Op::new(
                format!("elsewhere: {existing} renamed to {name}"),
                move |server| {
                    if server.has_mailbox(&existing) {
                        server.rename_mailbox(&existing, &name);
                    }
                },
            ));
        }

        self.random.pick(ops).expect("one can be created")
    }

    /// A mailbox rebuilt by its server: every copy under a new UID.
    fn rebuild(&self, server: &FakeImapServer) -> Op {
        let stores = self.stores(server);
        let path = self.random.pick(stores).expect("there are mailboxes");

        Op::new(
            format!("elsewhere: {path} rebuilt under a new UIDVALIDITY"),
            move |server| {
                if server.has_mailbox(&path) {
                    server.reset_uid_validity(&path);
                }
            },
        )
    }

    pub fn external(&self, server: &FakeImapServer) -> Op {
        let roll = self.random.below(20);
        let copy = self.random.pick(self.copies(server));

        match copy {
            Some(copy) if (6..17).contains(&roll) => {
                let changes = self.changes_to(server, copy);
                self.random.pick(changes).expect("a flag can be toggled")
            }
            Some(_) if (17..19).contains(&roll) => self.folder_change(server),
            Some(_) if roll == 19 => self.rebuild(server),
            _ => self.arrive(server),
        }
    }

    /// A change that lands while Kisa acts: mostly on a copy Kisa is acting on, which is where its
    /// picture of that copy goes stale.
    pub fn meanwhile(&self, server: &FakeImapServer, acted_on: &[(String, Uid)]) -> Op {
        let mut copies = self.copies(server);
        copies.retain(|copy| {
            acted_on
                .iter()
                .any(|(path, uid)| *path == copy.path && *uid == copy.message.uid)
        });

        match self.random.pick(copies) {
            Some(copy) if self.random.below(3) != 0 => {
                let changes = self.changes_to(server, copy);
                self.random.pick(changes).expect("a flag can be toggled")
            }
            _ => self.external(server),
        }
    }
}
