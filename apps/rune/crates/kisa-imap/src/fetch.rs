//! `UID FETCH`: asking for parts of messages, and reading the rows that come back.

use std::collections::BTreeMap;

use jiff::tz::TimeZone;
use kisa_contracts::EpochMs;
use kisa_mail::ids::{ModSeq, Uid};
use kisa_mail::session::{
    BodyStructureNode, FetchFields, FetchedMessage, HeaderFields, MessageEnvelope,
};

use crate::command::{Command, Unwritable, is_atom};
use crate::envelope::read_envelope;
use crate::failure::Failure;
use crate::js_date;
use crate::limits;
use crate::mailbox_name::NameEncoding;
use crate::structure::read_structure;
use crate::uid_set::UidSet;
use crate::wire::{Token, Unreadable, tokens};

/// One fetch.
pub(crate) struct Fetch<'a> {
    pub uids: &'a UidSet,
    pub fields: &'a FetchFields,
    pub changed_since: Option<ModSeq>,
    /// Mod-sequences can be asked for: the server keeps them for this mailbox.
    pub has_modseq: bool,
    /// The server knows Gmail's ids and labels.
    pub has_gmail: bool,
    /// Cuts each section off after this many bytes.
    pub max_bytes: Option<u64>,
    pub names: NameEncoding,
}

impl Fetch<'_> {
    pub fn command(&self) -> Result<Command<'static>, Unwritable> {
        let fields = self.fields;
        let command = Command::new("UID FETCH").word(&self.uids.to_string());

        let mut items: Vec<String> = [
            (true, "UID"),
            (fields.flags, "FLAGS"),
            (fields.structure, "BODYSTRUCTURE"),
            (fields.envelope, "ENVELOPE"),
            (fields.internal_date, "INTERNALDATE"),
            (fields.size, "RFC822.SIZE"),
            (
                fields.gmail && self.has_gmail,
                "X-GM-MSGID X-GM-THRID X-GM-LABELS",
            ),
            (self.has_modseq, "MODSEQ"),
        ]
        .into_iter()
        .filter(|(is_wanted, _)| *is_wanted)
        .map(|(_, item)| item.to_owned())
        .collect();

        match &fields.headers {
            HeaderFields::None => {}
            HeaderFields::All => items.push("BODY.PEEK[HEADER]".into()),
            HeaderFields::Named(names) => {
                if !names.iter().all(|name| is_atom(name)) {
                    return Err(Unwritable);
                }
                if !names.is_empty() {
                    items.push(format!("BODY.PEEK[HEADER.FIELDS ({})]", names.join(" ")));
                }
            }
        }

        for section in &fields.sections {
            if !is_section(section) {
                return Err(Unwritable);
            }
            let partial = self.max_bytes.map_or_else(String::new, |bytes| {
                // Counted in 32 bits; asking for nothing at all is not allowed.
                format!("<0.{}>", bytes.clamp(1, u64::from(u32::MAX)))
            });
            items.push(format!("BODY.PEEK[{}]{partial}", section.to_uppercase()));
        }

        let command = command.word(&format!("({})", items.join(" ")));

        Ok(match self.changed_since.filter(|_| self.has_modseq) {
            Some(modseq) => command.word(&format!("(CHANGEDSINCE {modseq})")),
            None => command,
        })
    }

    /// Reads the values of one `FETCH` response.
    fn read_row(&self, values: &[u8]) -> Result<Row, Unreadable> {
        let values = tokens(values)?;
        let items = values.first().and_then(Token::list).ok_or(Unreadable)?;
        let mut row = Row::default();

        for [name, value] in items.as_chunks().0 {
            match name {
                Token::Section { section, origin } if origin.unwrap_or(0) == 0 => {
                    self.read_section(section, value, &mut row);
                }
                Token::Atom(name) => match name.to_ascii_uppercase().as_slice() {
                    b"UID" => row.uid = value.number().filter(|&uid| uid > 0),
                    b"FLAGS" => row.flags = read_texts(value),
                    b"ENVELOPE" => row.envelope = read_envelope(value),
                    b"BODYSTRUCTURE" => row.structure = read_structure(value),
                    b"INTERNALDATE" => {
                        row.internal_date = value
                            .text()
                            .and_then(|date| js_date::parse(&date, &TimeZone::system()));
                    }
                    b"RFC822.SIZE" => row.size = value.number(),
                    b"MODSEQ" => {
                        let list = value.list().unwrap_or_default();
                        row.modseq = list.first().and_then(Token::number);
                    }
                    b"X-GM-MSGID" => row.gmail_message_id = read_id(value),
                    b"X-GM-THRID" => row.gmail_thread_id = read_id(value),
                    b"X-GM-LABELS" => {
                        row.gmail_labels = read_texts(value).map(|labels| {
                            let decoded = labels.iter().map(|label| self.names.decode(label));
                            decoded.collect()
                        });
                    }
                    _ => {}
                },
                _ => {}
            }
        }

        Ok(row)
    }

    fn read_section(&self, section: &[u8], value: &Token<'_>, row: &mut Row) {
        // `NIL` is a part the message does not have.
        let Some(bytes) = value.bytes() else {
            return;
        };
        let section = String::from_utf8_lossy(section).to_uppercase();
        let limit = self
            .max_bytes
            .and_then(|bytes| usize::try_from(bytes).ok())
            .unwrap_or(usize::MAX);
        let bytes = &bytes[..bytes.len().min(limit)];

        if let Some(asked) = self
            .fields
            .sections
            .iter()
            .find(|asked| asked.eq_ignore_ascii_case(&section))
        {
            row.sections
                .get_or_insert_default()
                .insert(asked.clone(), bytes.to_vec());
        } else if section == "HEADER" || section.starts_with("HEADER.FIELDS") {
            row.headers = Some(bytes.to_vec());
        }
    }
}

/// What one response says about one message. What it leaves out is `None`.
#[derive(Default)]
struct Row {
    uid: Option<Uid>,
    envelope: Option<MessageEnvelope>,
    flags: Option<Vec<String>>,
    gmail_labels: Option<Vec<String>>,
    gmail_message_id: Option<String>,
    gmail_thread_id: Option<String>,
    headers: Option<Vec<u8>>,
    internal_date: Option<EpochMs>,
    modseq: Option<ModSeq>,
    sections: Option<BTreeMap<String, Vec<u8>>>,
    size: Option<u64>,
    structure: Option<BodyStructureNode>,
}

impl Row {
    /// Adds what a later response says about the same message. The later one is right.
    fn merge(&mut self, later: Self) {
        fn replace<T>(value: &mut Option<T>, later: Option<T>) {
            if later.is_some() {
                *value = later;
            }
        }

        replace(&mut self.envelope, later.envelope);
        replace(&mut self.flags, later.flags);
        replace(&mut self.gmail_labels, later.gmail_labels);
        replace(&mut self.gmail_message_id, later.gmail_message_id);
        replace(&mut self.gmail_thread_id, later.gmail_thread_id);
        replace(&mut self.headers, later.headers);
        replace(&mut self.internal_date, later.internal_date);
        replace(&mut self.modseq, later.modseq);
        replace(&mut self.size, later.size);
        replace(&mut self.structure, later.structure);

        if let Some(later) = later.sections {
            self.sections.get_or_insert_default().extend(later);
        }
    }
}

/// The messages of one fetch as they come in. A server may split a message over several
/// responses, and put in others nobody asked for: flags another program changed meanwhile.
pub(crate) struct Rows<'a> {
    fetch: &'a Fetch<'a>,
    rows: BTreeMap<Uid, Row>,
    bytes: usize,
}

impl<'a> Rows<'a> {
    pub fn new(fetch: &'a Fetch<'a>) -> Self {
        Self {
            fetch,
            rows: BTreeMap::new(),
            bytes: 0,
        }
    }

    pub fn add(&mut self, values: &[u8]) -> Result<(), Failure> {
        let row = match self.fetch.read_row(values) {
            Ok(row) => row,
            Err(Unreadable) => {
                // A sender may be able to bring this about, through a server that does not
                // quote what it must. The other messages must not suffer for it.
                tracing::warn!(bytes = values.len(), "skipped a fetched message");
                return Ok(());
            }
        };
        // Without a UID it is about flags alone, and its position may already name another
        // message.
        let Some(uid) = row.uid.filter(|&uid| self.fetch.uids.contains(uid)) else {
            return Ok(());
        };

        self.bytes = self.bytes.saturating_add(values.len());

        if self.bytes > limits::COLLECTED_BYTES || self.rows.len() >= limits::COLLECTED_ROWS {
            return Err(Failure::Unreadable);
        }

        self.rows.entry(uid).or_default().merge(row);
        Ok(())
    }

    /// The messages by UID. Fails when one came without the flags or labels that were asked
    /// for: saved as empty, they would mark it unread, or take it out of every label.
    pub fn finish(self) -> Result<Vec<FetchedMessage>, Failure> {
        let fields = self.fetch.fields;
        let wants_labels = fields.gmail && self.fetch.has_gmail;

        self.rows
            .into_iter()
            .map(|(uid, row)| {
                if (fields.flags && row.flags.is_none())
                    || (wants_labels && row.gmail_labels.is_none())
                {
                    return Err(Failure::Unreadable);
                }

                Ok(FetchedMessage {
                    envelope: row.envelope,
                    flags: row.flags.unwrap_or_default(),
                    gmail_labels: row.gmail_labels.filter(|_| fields.gmail),
                    gmail_message_id: row.gmail_message_id.filter(|_| fields.gmail),
                    gmail_thread_id: row.gmail_thread_id.filter(|_| fields.gmail),
                    headers: row.headers,
                    internal_date: row.internal_date,
                    modseq: row.modseq,
                    sections: row.sections,
                    size: row.size,
                    structure: row.structure,
                    uid,
                })
            })
            .collect()
    }
}

/// `1.2`, `1.2.MIME`, `HEADER`.
fn is_section(section: &str) -> bool {
    !section.is_empty()
        && section
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'.')
}

/// Every text in a list, or `None` when any of them cannot be read.
fn read_texts(value: &Token<'_>) -> Option<Vec<String>> {
    let texts = value.list()?.iter().map(Token::text);

    texts.map(|text| text.map(Into::into)).collect()
}

/// Gmail's ids are numbers up to 64 bits, kept as they are written.
fn read_id(value: &Token<'_>) -> Option<String> {
    value.number::<u64>()?;
    value.text().map(Into::into)
}
