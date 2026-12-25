//! What the user wrote themselves, taken out of the mail they sent.
//!
//! A sent email also holds what others wrote, quoted below it, and it holds addresses and numbers that
//! say nothing about a style. None of that may reach a model, or stay with a style as an example.

use std::collections::HashSet;
use std::sync::LazyLock;

use kisa_contracts::{AccountId, MAX_STYLE_EMAILS};
use kisa_html::{
    BodyContent, is_forward_subject, quotes_someone, rendered_text, split_quoted_messages,
};
use kisa_text::{utf16, whitespace};
use regex::Regex;

use crate::host::SentEmail;

/// Shorter ones are no more than "Thanks!".
const MIN_CHARACTERS: usize = 40;
const MAX_CHARACTERS: usize = 1_500;
/// Of all emails together.
const MAX_ALL_CHARACTERS: usize = 45_000;
const MAX_SUBJECT_CHARACTERS: usize = 120;
const MAX_RECIPIENTS: usize = 3;
/// What Kisa puts around a signature it adds.
const SIGNATURE: &str = "data-kisa-signature";

/// Never printed: it has no `Debug`.
pub(crate) struct OwnEmail {
    pub account_id: AccountId,
    pub subject: String,
    pub to: Vec<String>,
    pub text: String,
}

/// The user's own words in the emails that have some, taking turns between the accounts, so that a busy
/// one does not crowd out the others. Each account's are given newest first.
pub(crate) fn own_emails(accounts: Vec<Vec<SentEmail>>) -> Vec<OwnEmail> {
    let mut accounts: Vec<_> = accounts.into_iter().map(Vec::into_iter).collect();
    let mut seen = HashSet::new();
    let mut emails = Vec::new();
    let mut remaining = MAX_ALL_CHARACTERS;

    while emails.len() < MAX_STYLE_EMAILS && !accounts.is_empty() {
        accounts.retain_mut(|account| {
            let next = account.find_map(|email| {
                let text = own_words(&email)?;
                // The same text sent to many shows no more than one of them.
                seen.insert(text.clone()).then_some((email, text))
            });
            let Some((email, text)) = next else {
                return false;
            };
            let length = utf16::len(&text);
            if length > remaining || emails.len() >= MAX_STYLE_EMAILS {
                return false;
            }
            remaining -= length;
            emails.push(OwnEmail {
                account_id: email.account_id,
                subject: utf16::prefix(&email.subject, MAX_SUBJECT_CHARACTERS).to_owned(),
                to: email.to.into_iter().take(MAX_RECIPIENTS).collect(),
                text,
            });
            true
        });
    }
    emails
}

/// `None` if there is too little, or no telling what of it is the user's. Leaving an email out costs
/// little; taking a stranger's words for the user's would pass them on.
fn own_words(email: &SentEmail) -> Option<String> {
    if is_forward_subject(&email.subject) {
        return None;
    }
    let (html, text) = (email.html.as_deref(), email.text.as_deref());
    let whole = || match html {
        Some(html) => Some(BodyContent::Html(html.to_owned())),
        None => text.map(|text| BodyContent::Text(text.to_owned())),
    };
    let reply = split_quoted_messages(html, text)
        .map(|split| split.reply)
        .or_else(whole)?;
    // The user may have answered below or between what is quoted, or forwarded something.
    if quotes_someone(&reply) {
        return None;
    }
    let reply = match reply {
        BodyContent::Html(html) => {
            let end = html
                .find(SIGNATURE)
                .and_then(|marker| html[..marker].rfind('<'))
                .unwrap_or(html.len());
            rendered_text(&html[..end])?
        }
        BodyContent::Text(text) => text,
    };
    let own: Vec<&str> = reply
        .lines()
        .map(str::trim_end)
        .take_while(|line| *line != "--")
        .collect();
    let own = without_private_parts(&own.join("\n"));
    let own = whitespace::trim(&own);
    if utf16::len(own) < MIN_CHARACTERS {
        return None;
    }
    Some(whitespace::trim(utf16::prefix(own, MAX_CHARACTERS)).to_owned())
}

/// Links, addresses and long numbers give way to a word for what they were.
fn without_private_parts(text: &str) -> String {
    static LINK: LazyLock<Regex> = LazyLock::new(|| {
        // Also without its scheme, if it leads further than to a site: what follows can be a key.
        Regex::new(
            r"(?i)\b(?:[a-z][a-z0-9+.-]*://|www\.|(?:[\p{L}\d_-]+\.)+\p{L}{2,}(?::\d+)?[/?#])[^\s<>]*",
        )
        .expect("compiles")
    });
    static ADDRESS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[^\s<>()\[\]:;,]+@[^\s<>()\[\]:;,]+").expect("compiles"));
    // A telephone, account or order number, also one written in groups.
    static NUMBER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\+?\d(?:[ \u{a0}./()-]{0,2}\d){5,}").expect("compiles"));
    static BLANK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\n[ \t]*(?:\n[ \t]*)+\n").expect("compiles"));

    let text = LINK.replace_all(text, "[link]");
    let text = ADDRESS.replace_all(&text, "[address]");
    let text = NUMBER.replace_all(&text, "[number]");
    BLANK.replace_all(&text, "\n\n").into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sent(account: &str, html: Option<&str>, text: Option<&str>) -> SentEmail {
        SentEmail {
            account_id: AccountId::new(account).expect("not empty"),
            html: html.map(str::to_owned),
            subject: "Re: Offer".into(),
            text: text.map(str::to_owned),
            to: Vec::new(),
        }
    }

    fn words(email: SentEmail) -> Option<String> {
        own_emails(vec![vec![email]]).pop().map(|email| email.text)
    }

    const OWN: &str = "Hi Ann,\n\nsounds good to me, let us do it that way.\n\nBest,\nMe";

    /// Someone else wrote them, and nobody asked whether a model may read it.
    #[test]
    fn what_others_wrote_is_left_out() {
        let quotes = [
            "On Mon, Jan 5, 2026 at 9:14 AM Ann <ann@example.com> wrote:\n> THEIRS",
            "Am 05.01.2026 um 09:14 schrieb Ann <ann@example.com>:\n\n> THEIRS",
            "-----Original Message-----\nFrom: Ann\nSent: Monday\nTo: Me\nSubject: Offer\n\nTHEIRS",
            "> THEIRS\n> THEIRS",
        ];
        for quote in quotes {
            let own = words(sent(
                "me@example.com",
                None,
                Some(&format!("{OWN}\n\n{quote}")),
            ));
            assert_eq!(own.as_deref(), Some(OWN), "{quote}");
        }

        let html = "<div>Hi Ann,</div><div>sounds good to me, let us do it that way.</div>\
                    <div data-kisa-signature=\"true\">Me, SIGNED</div>\
                    <div class=\"gmail_quote\"><div class=\"gmail_attr\">On Mon, Jan 5, 2026 at 9:14 AM \
                    Ann &lt;ann@example.com&gt; wrote:<br></div><blockquote class=\"gmail_quote\">\
                    THEIRS</blockquote></div>";
        let own = words(sent("me@example.com", Some(html), Some("THEIRS"))).expect("own words");
        assert!(own.starts_with("Hi Ann,\nsounds good"), "{own}");
        assert!(!own.contains("THEIRS") && !own.contains("SIGNED"), "{own}");
    }

    /// The conversation shows these whole. Here that would pass a stranger's words on as the user's.
    #[test]
    fn an_email_that_may_hold_words_of_others_is_not_used() {
        let own = "sounds good to me, let us do it that way and talk about it next week.";
        let gmail = "<div class=\"gmail_attr\">On Mon, Jan 5, 2026 at 9:14 AM Ann \
                     &lt;ann@example.com&gt; wrote:</div>";
        let forward = "---------- Forwarded message ---------";
        let html = [
            format!("<blockquote type=\"cite\"><p>THEIRS</p></blockquote><p>{own}</p>"),
            format!(
                "<div class=\"gmail_quote\">{gmail}<blockquote>THEIRS</blockquote></div><p>{own}</p>"
            ),
            format!("<p>{own}</p><blockquote>THEIRS</blockquote><p>{own}</p>"),
            format!("<div class=\"x_gmail_quote\">THEIRS</div><p>{own}</p>"),
            format!("<p>{own}</p><div>{forward}<br>From: Ann<br>Date: Monday<br>THEIRS</div>"),
            format!("<p>From: Ann<br>Sent: Monday<br>To: Me</p><p>THEIRS</p><p>{own}</p>"),
        ];
        for html in &html {
            assert!(
                words(sent("me@example.com", Some(html), None)).is_none(),
                "{html}"
            );
        }
        let text = [
            format!("On Mon, Jan 5, 2026, Ann wrote:\n> THEIRS\n\n{own}"),
            format!("{own}\n> THEIRS\n{own}"),
            format!("{own}\n\n{forward}\nFrom: Ann\nDate: Monday\n\nTHEIRS"),
            format!(
                "Ann <ann@example.com>, 5 Oca 2026 Pzt, 09:14 tarihinde sunu yazdi:\n> THEIRS\n{own}"
            ),
        ];
        for text in &text {
            assert!(
                words(sent("me@example.com", None, Some(text))).is_none(),
                "{text}"
            );
        }
    }

    /// Nothing in it tells where the forwarded message begins.
    #[test]
    fn a_forward_without_a_known_quote_is_not_used() {
        let mut email = sent("me@example.com", None, Some(OWN));
        email.subject = "Fwd: Offer".into();
        assert!(words(email).is_none());
    }

    #[test]
    fn links_addresses_and_long_numbers_are_left_out() {
        let text = "Pay to DE89 3704 0044 0532 0130 00 or call +49 (30) 123-4567. \
                    See https://bank.example/t?key=abc, join.example/r/KEY or app.example?t=KEY \
                    and/or write to ann@example.com by 14:30.";
        assert_eq!(
            words(sent("me@example.com", None, Some(text))).as_deref(),
            Some(
                "Pay to DE[number] or call [number]. See [link] [link] or [link] and/or write to [address] by 14:30."
            )
        );
    }

    /// These limits are what the user is told leaves the computer.
    #[test]
    fn no_more_mail_is_read_than_promised() {
        let emails = |account: &str, length: usize| -> Vec<SentEmail> {
            (0..100)
                .map(|at| {
                    let text = format!(
                        "{} {}",
                        ["a", "b"][at % 2].repeat(at + 1),
                        "x ".repeat(length)
                    );
                    sent(account, None, Some(&text))
                })
                .collect()
        };
        let short = own_emails(vec![
            emails("a@example.com", 50),
            emails("b@example.com", 50),
        ]);
        assert_eq!(short.len(), MAX_STYLE_EMAILS);
        let of_first = short.iter().filter(|it| it.account_id == "a@example.com");
        assert!(of_first.count() >= MAX_STYLE_EMAILS / 2);

        let long = own_emails(vec![emails("a@example.com", 5_000)]);
        assert!(
            long.iter()
                .all(|email| utf16::len(&email.text) <= MAX_CHARACTERS)
        );
        assert_eq!(long.len(), 30);
    }
}
