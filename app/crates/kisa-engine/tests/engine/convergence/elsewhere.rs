//! What an account's other mail clients do to its server. Every choice comes from the sequence's
//! random numbers.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use kisa_demo::MemoryServer;
use kisa_mail::session::{FetchFields, FetchedMessage, ImapMailbox};
use kisa_mail::store::DialectKind;

use crate::support::mail::{ALL_MAIL, Mail};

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

#[derive(Clone)]
pub struct Elsewhere {
    dialect: DialectKind,
    made: Arc<AtomicU32>,
    random: Random,
}

fn mailboxes(server: &MemoryServer) -> Vec<ImapMailbox> {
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

impl Elsewhere {
    pub fn new(dialect: DialectKind, random: Random) -> Self {
        Self {
            dialect,
            made: Arc::default(),
            random,
        }
    }

    pub fn dialect(&self) -> DialectKind {
        self.dialect
    }

    fn is_gmail(&self) -> bool {
        self.dialect == DialectKind::Gmail
    }

    /// The mailboxes mail lives in, as the dialect reads them.
    fn stores(&self, server: &MemoryServer) -> Vec<String> {
        self.dialect
            .synced_mailboxes(&mailboxes(server))
            .into_iter()
            .map(|mailbox| mailbox.path.clone())
            .collect()
    }

    fn folders(&self, server: &MemoryServer) -> Vec<String> {
        self.dialect
            .user_labels(&mailboxes(server))
            .into_iter()
            .map(|label| label.path)
            .collect()
    }

    /// Changes one thing, and says what.
    pub fn change(&self, server: &MemoryServer) -> String {
        match self.random.below(20) {
            0..7 => self.arrive(server),
            7..17 => self.change_a_copy(server),
            17..19 => self.change_a_folder(server),
            _ => {
                let path = self.random.pick(self.stores(server)).expect("an Inbox");
                server.reset_uid_validity(&path);

                format!("{path} is rebuilt")
            }
        }
    }

    /// Mail that names its owner, so that mail in the wrong account is seen to be.
    pub fn arrive(&self, server: &MemoryServer) -> String {
        let serial = self.made.fetch_add(1, Ordering::Relaxed) + 1;
        let id = serial.to_string();
        let parent = 1 + self.random.below(serial as usize);
        let owner = server.account_id();
        let references = format!("References: <{parent}@example.org>");
        let headers: &[&str] = if self.random.below(3) == 0 && parent < serial as usize {
            &[&references]
        } else {
            &[]
        };
        let flags: Vec<&str> = ["\\Seen", "\\Flagged"]
            .into_iter()
            .filter(|_| self.random.below(3) == 0)
            .collect();
        let mail = Mail {
            body: &format!("<p>Text {serial} to {owner}</p>"),
            flags: &flags,
            headers,
            later: i64::from(serial) * 1000,
            subject: &format!("Mail {serial} to {owner}"),
            thread: Some(&(1 + parent / 2).to_string()),
            ..Mail::new(&id)
        };

        if self.is_gmail() {
            let mut labels = vec!["\\Inbox".to_owned(), "\\Important".to_owned()];
            labels.extend(self.folders(server));
            labels.retain(|label| label == "\\Inbox" || self.random.below(4) == 0);
            mail.deliver_to_gmail(server, &as_strs(&labels));

            return format!("mail {serial} arrives labelled {labels:?}");
        }

        let mut paths = vec!["INBOX".to_owned(); 4];
        paths.extend(self.stores(server));
        let path = self.random.pick(paths).expect("there is an Inbox");
        mail.deliver(server, &path);

        format!("mail {serial} arrives in {path}")
    }

    fn change_a_copy(&self, server: &MemoryServer) -> String {
        let stores = self.stores(server);
        let fields = FetchFields {
            flags: true,
            gmail: true,
            ..FetchFields::default()
        };
        let copies: Vec<(String, FetchedMessage)> = server
            .snapshot(&fields)
            .into_iter()
            .filter(|held| stores.contains(&held.mailbox.path))
            .flat_map(|held| {
                let path = held.mailbox.path;

                held.messages
                    .into_iter()
                    .map(move |message| (path.clone(), message))
            })
            .collect();

        let Some((path, message)) = self.random.pick(copies) else {
            return self.arrive(server);
        };
        let uid = message.uid;
        let mut others = stores;
        others.retain(|other| *other != path);
        let destination = self.random.pick(others).expect("there are other folders");
        let in_all_mail = self.is_gmail() && path == ALL_MAIL;

        match self.random.below(6) {
            0 => {
                server.move_message(&path, uid, &destination);

                format!("{path} #{uid} is moved to {destination}")
            }
            1 if !self.is_gmail() => {
                server.copy_message(&path, uid, &destination);

                format!("{path} #{uid} is copied to {destination}")
            }
            // Gmail keeps a message in All Mail until it is trashed.
            2 if !in_all_mail => {
                server.expunge(&path, uid);

                format!("{path} #{uid} is deleted for good")
            }
            3 if in_all_mail => {
                let mut labels = vec!["\\Inbox".to_owned()];
                labels.extend(self.folders(server));
                let label = self.random.pick(labels).expect("there is the Inbox");
                let labels = toggled(&message.gmail_labels.unwrap_or_default(), &label);
                server.set_gmail_labels(&path, uid, &as_strs(&labels));

                format!("label {label} is toggled on {path} #{uid}")
            }
            _ => {
                let flag = ["\\Seen", "\\Flagged"][self.random.below(2)];
                server.set_flags(&path, uid, &as_strs(&toggled(&message.flags, flag)));

                format!("{flag} is toggled on {path} #{uid}")
            }
        }
    }

    fn change_a_folder(&self, server: &MemoryServer) -> String {
        let serial = self.made.fetch_add(1, Ordering::Relaxed) + 1;
        let name = format!("Folder {serial}");

        match (self.random.below(3), self.random.pick(self.folders(server))) {
            (0, Some(existing)) => {
                server.remove_mailbox(&existing);

                format!("{existing} is deleted")
            }
            (1, Some(existing)) => {
                server.rename_mailbox(&existing, &name);

                format!("{existing} is renamed to {name}")
            }
            _ => {
                server.add_mailbox(&name);

                format!("{name} is made")
            }
        }
    }
}
