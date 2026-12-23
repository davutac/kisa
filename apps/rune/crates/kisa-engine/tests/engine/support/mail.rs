//! The servers and messages the tests use.

use kisa_contracts::AccountId;
use kisa_demo::MemoryServer;
use kisa_demo::server::{
    Delivery, FOLDER_SERVER_CAPABILITIES, Folder, GMAIL_SERVER_CAPABILITIES, Message, ServerKind,
    ServerOptions,
};
use kisa_mail::ids::Uid;
use kisa_mail::store::DialectKind;

use super::NOW;

pub const ALL_MAIL: &str = "[Gmail]/All Mail";
pub const TRASH: &str = "[Gmail]/Trash";

const GMAIL_FOLDERS: &[Folder<'_>] = &[
    Folder::named("INBOX"),
    Folder::special(ALL_MAIL, "\\All"),
    Folder::special("[Gmail]/Drafts", "\\Drafts"),
    Folder::special("[Gmail]/Sent Mail", "\\Sent"),
    Folder::special("[Gmail]/Spam", "\\Junk"),
    Folder::special(TRASH, "\\Trash"),
    Folder::named("Receipts"),
];

const FOLDERS: &[Folder<'_>] = &[
    Folder::named("INBOX"),
    Folder::special("Archive", "\\Archive"),
    Folder::special("Deleted Messages", "\\Trash"),
    Folder::special("Drafts", "\\Drafts"),
    Folder::special("Junk", "\\Junk"),
    Folder::special("Sent Messages", "\\Sent"),
    Folder::named("Receipts"),
];

fn server(id: &AccountId, kind: ServerKind, extra: &[&str]) -> MemoryServer {
    let (capabilities, folders) = match kind {
        ServerKind::Gmail => (GMAIL_SERVER_CAPABILITIES, GMAIL_FOLDERS),
        ServerKind::Folders => (FOLDER_SERVER_CAPABILITIES, FOLDERS),
    };
    let capabilities: Vec<&str> = capabilities.iter().chain(extra).copied().collect();

    MemoryServer::new(ServerOptions {
        account_id: id.clone(),
        capabilities: &capabilities,
        files_sent_mail: false,
        folders,
        kind,
    })
}

/// A server that is polled: it has neither `IDLE` nor `CONDSTORE`.
pub fn gmail(id: &AccountId) -> (MemoryServer, DialectKind) {
    (server(id, ServerKind::Gmail, &[]), DialectKind::Gmail)
}

pub fn folders(id: &AccountId) -> (MemoryServer, DialectKind) {
    (server(id, ServerKind::Folders, &[]), DialectKind::Generic)
}

/// A server that can be waited on, and tells what changed since when.
pub fn live_gmail(id: &AccountId) -> (MemoryServer, DialectKind) {
    (
        server(id, ServerKind::Gmail, &["CONDSTORE", "IDLE"]),
        DialectKind::Gmail,
    )
}

pub fn live_folders(id: &AccountId) -> (MemoryServer, DialectKind) {
    (
        server(id, ServerKind::Folders, &["CONDSTORE", "IDLE"]),
        DialectKind::Generic,
    )
}

/// Mail in the making. By default it is unread, plain and from Ann.
#[derive(Clone)]
pub struct Mail<'a> {
    pub body: &'a str,
    pub content_type: &'a str,
    pub flags: &'a [&'a str],
    pub from: &'a str,
    /// Whole lines, without line ends.
    pub headers: &'a [&'a str],
    pub id: &'a str,
    /// Milliseconds after every other message.
    pub later: i64,
    pub subject: &'a str,
    /// On Gmail. The message's own id when left out.
    pub thread: Option<&'a str>,
}

impl<'a> Mail<'a> {
    pub fn new(id: &'a str) -> Self {
        Self {
            body: "<p>Hello</p>",
            content_type: "text/html; charset=utf-8",
            flags: &[],
            from: "Ann <ann@example.org>",
            headers: &[],
            id,
            later: 0,
            subject: "Lunch",
            thread: None,
        }
    }

    pub fn message(&self) -> Message {
        let mut raw = format!(
            "From: {}\r\nTo: me@example.com\r\nSubject: {}\r\nMessage-ID: <{}@example.org>\r\n",
            self.from, self.subject, self.id
        );

        for header in self.headers {
            raw.extend([header, "\r\n"]);
        }

        raw.extend(["Content-Type: ", self.content_type, "\r\n\r\n", self.body]);

        Message::parse(raw.as_bytes())
    }

    fn delivery(&self) -> Delivery {
        Delivery {
            flags: self.flags.iter().map(|flag| (*flag).to_owned()).collect(),
            internal_date: NOW - 3_600_000 + self.later,
            ..Delivery::default()
        }
    }

    /// Arrives in a folder.
    pub fn deliver(&self, server: &MemoryServer, path: &str) -> Uid {
        server.deliver(path, self.message(), self.delivery())
    }

    /// Arrives in Gmail with these labels. Its cached id is the one it was made with.
    pub fn deliver_to_gmail(&self, server: &MemoryServer, labels: &[&str]) -> Uid {
        server.deliver(
            ALL_MAIL,
            self.message(),
            Delivery {
                gmail_labels: labels.iter().map(|label| (*label).to_owned()).collect(),
                gmail_message_id: Some(self.id.to_owned()),
                gmail_thread_id: Some(self.thread.unwrap_or(self.id).to_owned()),
                ..self.delivery()
            },
        )
    }
}

/// A sign-in message whose code is in a header, as `OTP-Token` puts it.
pub fn code_header(code: &str) -> String {
    format!("OTP-Token: \"{code}\"; origin=\"https://example.com\"")
}
