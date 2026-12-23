//! What a server sends is hostile: it may come in any pieces, be cut, garbled or endless.

use std::time::Duration;

use kisa_mail::errors::MailError;
use kisa_mail::session::{
    FetchFields, FetchedMessage, HeaderFields, ImapSession as _, MailboxSearch, UidSelection,
    WatchOptions,
};
use tokio_util::sync::CancellationToken;

use super::server::{PLAIN, Server, VALIDITY};
use crate::framing::{FrameDecoder, FrameLimits, TooLarge};
use crate::response::Response;

/// Answers of every shape, with literals that hold line breaks, brackets and what looks like
/// other answers.
const ANSWER: &str = concat!(
    "* 1 FETCH (UID 5 FLAGS (\\Seen) BODY[1] {29}\r\n* 9 EXPUNGE\r\n) {5}\r\nK9 OK {3}",
    " X-GM-LABELS (\\Inbox {3}\r\na\"b \"c\\\"d\" \"&AOk-\"))\r\n",
    "* 2 EXISTS\r\n",
    "* 2 FETCH (UID 6 FLAGS () BODY[1] {0}\r\n X-GM-LABELS ()",
    " ENVELOPE (\"Fri, 17 Jul 2026 09:44:20 +0000\" {4}\r\n(\r\n) ((\"A\" NIL \"a\" \"b.c\")",
    " (NIL NIL \"group\" NIL)) NIL NIL NIL NIL NIL NIL \"<x@y>\")",
    " BODYSTRUCTURE ((\"TEXT\" \"HTML\" (\"NAME*0*\" \"utf-8''%41\" \"NAME*1\" {1}\r\nb) NIL NIL",
    " \"8BIT\" 3 1 NIL (\"INLINE\" NIL))(\"MESSAGE\" \"RFC822\" NIL NIL NIL \"7BIT\" 9",
    " (NIL NIL NIL NIL NIL NIL NIL NIL NIL NIL) (\"TEXT\" \"PLAIN\" NIL NIL NIL \"7BIT\" 1 1)",
    " 3) \"MIXED\"))\r\n",
    "* OK [HIGHESTMODSEQ 12] still here\r\n",
    "$ OK [READ-ONLY] done\r\n",
);

fn everything() -> FetchFields {
    FetchFields {
        envelope: true,
        flags: true,
        gmail: true,
        headers: HeaderFields::All,
        internal_date: true,
        sections: vec!["1".into()],
        size: true,
        structure: true,
    }
}

fn frames(pieces: &[&[u8]]) -> Vec<Vec<u8>> {
    let mut decoder = FrameDecoder::default();
    let mut frames = Vec::new();

    for piece in pieces {
        decoder.feed(piece);
        while let Some(frame) = decoder.next_frame().expect("nothing is too large") {
            frames.push(frame);
        }
    }
    frames
}

/// Read at the wrong place, the text of a message would be taken for what the server says.
#[test]
fn responses_are_the_same_wherever_they_are_split() {
    let bytes = ANSWER.as_bytes();
    let whole = frames(&[bytes]);
    assert_eq!(whole.len(), 5);

    for at in 0..=bytes.len() {
        assert_eq!(
            frames(&[&bytes[..at], &bytes[at..]]),
            whole,
            "split at {at}"
        );
    }
    for size in 1..40 {
        assert_eq!(frames(&bytes.chunks(size).collect::<Vec<_>>()), whole);
    }
}

async fn fetch(server: Server) -> Result<Vec<FetchedMessage>, MailError> {
    let (mut session, _) = server.session().await;
    let selection = UidSelection::Uids(vec![5, 6]);
    session
        .fetch("INBOX", VALIDITY, &selection, &everything(), None)
        .await
}

/// The same through a whole session, compressed too.
#[tokio::test(start_paused = true)]
async fn messages_are_the_same_however_slowly_they_come() {
    let gmail = "IMAP4rev1 AUTH=PLAIN X-GM-EXT-1";
    let compressed = "IMAP4rev1 AUTH=PLAIN X-GM-EXT-1 COMPRESS=DEFLATE";
    let server = |capabilities| Server::new(capabilities).on("UID FETCH", &[ANSWER]);
    let whole = fetch(server(gmail)).await.expect("the fetch works");

    let sections = whole[0].sections.as_ref().expect("a section was sent");
    assert_eq!(sections["1"], b"* 9 EXPUNGE\r\n) {5}\r\nK9 OK {3}");
    assert_eq!(
        whole[0].gmail_labels.as_deref(),
        Some(
            [
                "\\Inbox".to_owned(),
                "a\"b".into(),
                "c\"d".into(),
                "é".into()
            ]
            .as_slice()
        )
    );
    assert_eq!(whole.len(), 2);

    for (capabilities, capacities) in [
        (gmail, [1, 2, 3, 64]),
        // A compressed command ends in bytes that say nothing. A connection too small for them
        // would hold both ends up, each waiting for the other to read.
        (compressed, [7, 8, 9, 64]),
    ] {
        for capacity in capacities {
            let read = fetch(server(capabilities).capacity(capacity)).await;
            assert!(
                read.as_ref() == Ok(&whole),
                "{capabilities}, {capacity} bytes at a time"
            );
        }
    }
}

/// Numbers that are the same in every run (SplitMix64).
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^ (mixed >> 31)
    }

    fn below(&mut self, end: usize) -> usize {
        usize::try_from(self.next() % u64::try_from(end).expect("it fits")).expect("it fits")
    }

    /// An honest answer with a few bytes changed, taken out or repeated.
    fn garble(&mut self, text: &str) -> String {
        const BYTES: &[u8] = b"(){}[]<>\"\\*+-~ \r\n0129KNILUID=?'%";
        let mut bytes = text.as_bytes().to_vec();

        for _ in 0..=self.below(6) {
            let at = self.below(bytes.len());
            match self.below(4) {
                0 => bytes[at] = BYTES[self.below(BYTES.len())],
                1 => bytes.insert(at, BYTES[self.below(BYTES.len())]),
                2 => {
                    let end = (at + self.below(20)).min(bytes.len());
                    bytes.drain(at..end);
                }
                _ => {
                    let end = (at + self.below(60)).min(bytes.len());
                    let piece = bytes[at..end].to_vec();
                    bytes.splice(at..at, piece);
                }
            }
            if bytes.is_empty() {
                bytes.push(b'*');
            }
        }

        String::from_utf8(bytes).expect("the answer and what is put in are ASCII")
    }
}

/// Whatever comes, every call ends, and what it returns is about the messages asked for.
#[tokio::test(start_paused = true)]
async fn garbled_answers_do_no_harm() {
    let mut random = Random(2026);
    let listed = "* LIST (\\Sent) \"/\" {4}\r\nSent\r\n* LIST () NIL \"&AOk-\"\r\n$ OK\r\n";
    let status = "* STATUS INBOX (MESSAGES 1 UIDNEXT 2 UIDVALIDITY 3 UNSEEN 0)\r\n$ OK\r\n";
    let found = "* SEARCH 5 6 (MODSEQ 4)\r\n* ESEARCH (TAG \"K1\") UID ALL 5:9,12\r\n$ OK\r\n";
    let news = "+ idling\r\n* 4 EXISTS\r\n* 2 EXPUNGE\r\n* VANISHED 5:6\r\n";
    let (mut read, mut failed) = (0, 0);

    for _ in 0..1500 {
        let (mut session, _) = Server::new("IMAP4rev1 AUTH=PLAIN X-GM-EXT-1 IDLE")
            .on(
                "EXAMINE",
                &[&random.garble(&super::server::selected(VALIDITY))],
            )
            .on("UID FETCH", &[&random.garble(ANSWER)])
            .on("UID SEARCH", &[&random.garble(found)])
            .on("LIST", &[&random.garble(listed)])
            .on("STATUS", &[&random.garble(status)])
            .on("IDLE", &[&random.garble(news)])
            .on("DONE", &["$ OK\r\n"])
            .session()
            .await;
        let selection = UidSelection::Uids(vec![5, 6]);

        let _ = session.list_mailboxes().await;
        let _ = session.status("INBOX").await;
        let _ = session.search("INBOX", VALIDITY, &MailboxSearch::All).await;
        match session
            .fetch("INBOX", VALIDITY, &selection, &everything(), None)
            .await
        {
            Ok(messages) => {
                assert!(messages.iter().all(|message| [5, 6].contains(&message.uid)));
                read += 1;
            }
            Err(_) => failed += 1,
        }
        let options = WatchOptions {
            max: Duration::from_secs(60),
            stop: CancellationToken::new(),
        };
        let _ = session.watch("INBOX", options).await;
    }

    // Both ways were taken many times.
    assert!(read > 100 && failed > 100, "{read} read, {failed} failed");
}

/// Bytes that were never an answer, through everything that reads one.
#[test]
fn noise_does_not_panic() {
    let mut random = Random(7);
    let mut responses = 0;

    for _ in 0..20_000 {
        let mut decoder = FrameDecoder::with_limits(FrameLimits {
            literal: 50,
            response: 200,
        });
        let mut noise = b"* 1 FETCH (".to_vec();
        noise.truncate(random.below(12));
        for _ in 0..random.below(300) {
            noise.push(match random.below(3) {
                0 => b"(){}[]\" \r\n"[random.below(10)],
                _ => random.next().to_le_bytes()[0],
            });
        }

        for piece in noise.chunks(random.below(50) + 1) {
            decoder.feed(piece);
            while let Ok(Some(frame)) = decoder.next_frame() {
                assert!(frame.len() <= 200);
                if let Ok(Response::Data { values, .. } | Response::Fetch(values)) =
                    Response::read(&frame)
                {
                    let _ = crate::wire::tokens(values);
                    responses += 1;
                }
            }
        }
    }

    assert!(responses > 1000, "{responses}");
}

#[test]
fn what_is_kept_has_an_end() {
    let limits = FrameLimits {
        literal: 100,
        response: 250,
    };
    let feed = |piece: &str| {
        let mut decoder = FrameDecoder::with_limits(limits);
        for _ in 0..50 {
            decoder.feed(piece.as_bytes());
            decoder.next_frame()?;
        }
        Ok(())
    };

    // An endless line, a literal nobody could hold, and endlessly many small ones.
    assert_eq!(feed(&"x".repeat(50)), Err(TooLarge));
    assert_eq!(feed("* {101}\r\n"), Err(TooLarge));
    assert_eq!(feed("* {99999999999999999999999}\r\n"), Err(TooLarge));
    assert_eq!(feed("* {80}\r\n"), Err(TooLarge));
    assert_eq!(feed("* 1 EXISTS\r\n"), Ok(()));
}

/// A server that announces more than it may is left, before any of it is read.
#[tokio::test]
async fn a_literal_that_is_too_large_ends_the_connection() {
    let (mut session, _) = Server::new(PLAIN)
        .on("LIST", &["* LIST () \"/\" {4294967296}\r\n"])
        .session()
        .await;

    assert!(matches!(
        session.list_mailboxes().await,
        Err(MailError::Protocol { .. })
    ));
    assert!(!session.is_usable());
}

/// Silence ends a command, and a server that never stops talking cannot be waited out: only
/// what is kept of it is bounded.
#[tokio::test(start_paused = true)]
async fn a_silent_server_is_given_up() {
    let begun = tokio::time::Instant::now();
    let (mut session, _) = Server::new(PLAIN)
        .on("LIST", &["* LIST () \"/\" half"])
        .session()
        .await;

    assert!(matches!(
        session.list_mailboxes().await,
        Err(MailError::Connection { .. })
    ));
    assert_eq!(begun.elapsed(), crate::limits::SILENCE);
    assert!(!session.is_usable());
}
