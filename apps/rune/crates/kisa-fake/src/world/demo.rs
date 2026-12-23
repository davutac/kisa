//! The sample mail.

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use kisa_contracts::{
    Account, AccountId, AccountProvider, EpochMs, LabelId, MessageId, ThreadId, ThreadKey,
};
use kisa_mail::ids::{SystemLabel, user_label_id};
use serde::Deserialize;

use super::FakeWorld;
use super::labels::UserLabel;
use super::mail::{Attachment, Copy, Letter, Message, Person};

const DEMO_MAILBOX: &str = include_str!("../../data/demo-mailbox.json");
const MINUTE: EpochMs = 60_000;

#[derive(Deserialize)]
struct DemoMailbox {
    accounts: Vec<DemoAccount>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DemoAccount {
    display_name: String,
    email: String,
    labels: Vec<String>,
    provider: String,
    threads: Vec<DemoThread>,
}

#[derive(Deserialize)]
struct DemoThread {
    /// Where the conversation is: `INBOX`, `Archive`, `Junk`, `Trash` or a label.
    folders: Vec<String>,
    id: String,
    messages: Vec<DemoMessage>,
    subject: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DemoMessage {
    #[serde(default)]
    attachments: Vec<DemoAttachment>,
    #[serde(default)]
    cc: Vec<String>,
    code: Option<String>,
    from: DemoPerson,
    html: String,
    id: String,
    #[serde(default)]
    important: bool,
    minutes_ago: EpochMs,
    #[serde(default)]
    starred: bool,
    to: Vec<String>,
    #[serde(default)]
    unread: bool,
}

#[derive(Deserialize)]
struct DemoPerson {
    address: String,
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DemoAttachment {
    data: String,
    filename: String,
    media_type: String,
}

impl DemoAttachment {
    fn into_attachment(self, index: usize) -> Attachment {
        Attachment {
            bytes: BASE64_STANDARD
                .decode(self.data)
                .expect("generated base64")
                .into(),
            content_id: None,
            filename: self.filename,
            media_type: self.media_type,
            section: (index + 2).to_string(),
        }
    }
}

/// The label a folder gives. Archive has none.
fn folder_label(folder: &str) -> Option<LabelId> {
    match folder {
        "Archive" => None,
        "INBOX" => Some(SystemLabel::Inbox.into()),
        "Junk" => Some(SystemLabel::Spam.into()),
        "Trash" => Some(SystemLabel::Trash.into()),
        label => Some(user_label_id(label)),
    }
}

/// Where the demo's servers file a message. What the user wrote is in Sent alone. The rest has a
/// copy in each folder, or on Gmail one copy with all their labels.
fn file(message: &DemoMessage, folders: &[String], is_own: bool, is_gmail: bool) -> Vec<Copy> {
    let mut flags: Vec<LabelId> = Vec::new();

    if message.unread {
        flags.push(SystemLabel::Unread.into());
    }

    if message.starred {
        flags.push(SystemLabel::Starred.into());
    }

    if is_gmail && message.important {
        flags.push(SystemLabel::Important.into());
    }

    let copy = |places: Vec<LabelId>| Copy::new(flags.iter().cloned().chain(places).collect());

    if is_own {
        vec![copy(vec![SystemLabel::Sent.into()])]
    } else if is_gmail {
        vec![copy(
            folders
                .iter()
                .filter_map(|folder| folder_label(folder))
                .collect(),
        )]
    } else {
        folders
            .iter()
            .map(|folder| copy(folder_label(folder).into_iter().collect()))
            .collect()
    }
}

impl FakeWorld {
    /// Adds the demo's first `count` accounts with their mail, dated back from now and indexed in
    /// full.
    pub fn add_demo_accounts(&mut self, count: usize) {
        let demo: DemoMailbox = serde_json::from_str(DEMO_MAILBOX).expect("the generated mailbox");

        for account in demo.accounts.into_iter().take(count) {
            self.add_demo_account(account);
        }
    }

    fn add_demo_account(&mut self, account: DemoAccount) {
        let account_id = AccountId::new(account.email.as_str()).expect("a demo address");
        let provider = AccountProvider::parse(&account.provider).expect("a demo provider");
        self.accounts.push(Account {
            account_id: account_id.clone(),
            display_name: Some(account.display_name),
            provider,
        });
        self.labels.extend(
            account
                .labels
                .iter()
                .map(|path| UserLabel::new(account_id.clone(), path)),
        );

        for thread in account.threads {
            let key = ThreadKey {
                account_id: account_id.clone(),
                thread_id: ThreadId::new(thread.id).expect("a demo thread id"),
            };

            for (position, message) in thread.messages.into_iter().enumerate() {
                let is_own = message.from.address == account.email;
                let copies = file(
                    &message,
                    &thread.folders,
                    is_own,
                    provider == AccountProvider::Gmail,
                );
                let domain = message.from.address.rsplit('@').next().unwrap_or_default();
                let letter = Letter {
                    attachments: message
                        .attachments
                        .into_iter()
                        .enumerate()
                        .map(|(index, attachment)| attachment.into_attachment(index))
                        .collect(),
                    bcc: Vec::new(),
                    cc: message.cc,
                    copies,
                    html: message.html,
                    id: MessageId::new(message.id).expect("a demo message id"),
                    otp_token: message
                        .code
                        .map(|code| format!("\"{code}\"; origin=\"https://{domain}\"")),
                    sent_at: self.now() - message.minutes_ago * MINUTE,
                    subject: if position == 0 {
                        thread.subject.clone()
                    } else {
                        format!("Re: {}", thread.subject)
                    },
                    to: message.to,
                    from: Person {
                        address: message.from.address,
                        name: Some(message.from.name),
                    },
                };
                self.messages.push(Message::new(key.clone(), letter));
            }
        }

        self.progress.push(self.complete_progress(&account_id));
    }
}
