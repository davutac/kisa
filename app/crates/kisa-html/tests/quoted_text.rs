//! Where a plain-text body's trailing quote begins, and that a body whose
//! quote must stay in view is left whole. A wrong answer hides what the sender
//! wrote. The same patterns place the cut in an HTML message.

use kisa_html::{
    QuoteSender, find_quoted_text_start, is_forward_subject, match_quoted_messages,
    parse_quote_sender, split_quoted_text_chain,
};

const JONAS_WROTE: &str = "On Wed, Nov 26, 2026 at 12:17 PM Jonas Aalto <jonas@example.com> wrote:";

fn assert_start(lines: &[&str], expected: Option<usize>) {
    assert_eq!(find_quoted_text_start(lines), expected, "{lines:?}");
}

#[test]
fn finds_a_gmail_replys_quote_at_its_attribution() {
    assert_start(
        &[
            "Sounds good, see you then.",
            "",
            JONAS_WROTE,
            "> The team loved it.",
            ">",
            "> Jonas",
        ],
        Some(2),
    );
}

#[test]
fn joins_an_attribution_that_the_senders_client_wrapped() {
    assert_start(
        &[
            "Ok.",
            "",
            "On Wed, Nov 26, 2026 at 12:17 PM Jonas Aalto",
            "<jonas@example.com> wrote:",
            "",
            "> hi",
        ],
        Some(2),
    );
}

#[test]
fn keeps_the_replys_last_line_out_of_an_attribution_right_under_it() {
    assert_start(
        &[
            "Hi Jonas,",
            "Thanks for this.",
            "Jonas Aalto <jonas@example.com> wrote:",
            "> hi",
        ],
        Some(2),
    );
}

#[test]
fn keeps_a_replys_sentence_that_opens_with_on_out_of_the_attribution() {
    assert_start(
        &[
            "On Monday we ship.",
            "Jonas Aalto <jonas@example.com> wrote:",
            "> hi",
        ],
        Some(1),
    );
}

#[test]
fn knows_the_headers_clients_write() {
    for header in [
        "Am Mi., 26. Nov. 2026 um 12:17 Uhr schrieb Jonas Aalto <jonas@example.com>:",
        "Le mer. 26 nov. 2026 à 12:17, Jonas Aalto <jonas@example.com> a écrit :",
        "El mié, 26 nov 2026 a las 12:17, Jonas Aalto (<jonas@example.com>) escribió:",
        "Em qua., 26 de nov. de 2026 às 12:17, Jonas Aalto <jonas@example.com> escreveu:",
        "Il giorno mer 26 nov 2026 alle ore 12:17 Jonas Aalto <jonas@example.com> ha scritto:",
        "Op wo 26 nov 2026 om 12:17 schreef Jonas Aalto <jonas@example.com>:",
        "Den ons 26 nov. 2026 kl 12:17 skrev Jonas Aalto <jonas@example.com>:",
        "W dniu 26.11.2026 o 12:17, Jonas Aalto pisze:",
        "26 Kas 2026 Çar, saat 12:17 tarihinde Jonas Aalto <jonas@example.com> şunu yazdı:",
        "26.11.2026, 12:17, Jonas Aalto пишет:",
        "2026年11月26日(水) 12:17 Jonas Aalto <jonas@example.com>:",
        "Jonas Aalto <jonas@example.com> 于2026年11月26日周三 12:17写道：",
        "2026년 11월 26일 (수) 오후 12:17, Jonas Aalto <jonas@example.com>님이 작성:",
        "-----Original Message-----",
    ] {
        assert_start(&["Thanks.", "", header, "> hi"], Some(2));
    }
}

/// What may stand between an attribution's fixed words is bounded, as the
/// patterns of the TypeScript app bound it.
#[test]
fn reads_an_overlong_attribution_as_text() {
    let attribution = |length| format!("On {} wrote:", "x".repeat(length));

    assert_start(&["Ok.", &attribution(300), "Hello."], Some(1));
    assert_start(&["Ok.", &attribution(301), "Hello."], None);
}

#[test]
fn starts_an_outlook_quote_at_the_rule_over_its_header_block() {
    assert_start(
        &[
            "Thanks, approved.",
            "",
            "________________________________",
            "From: Jonas Aalto <jonas@example.com>",
            "Sent: Wednesday, November 26, 2026 12:17 PM",
            "To: Maya Lindqvist <maya@example.com>",
            "Subject: Rebrand",
            "",
            "The team loved it.",
        ],
        Some(2),
    );
}

#[test]
fn reads_a_from_line_in_prose_as_prose() {
    assert_start(
        &[
            "From: the shop managers, two notes.",
            "",
            "Menu boards need larger prices.",
        ],
        None,
    );
}

#[test]
fn folds_a_trailing_quote_with_an_attribution_it_does_not_know() {
    assert_start(
        &["Agreed.", "", "Jonas Aalto kirjoitti:", "> hi", "> there"],
        Some(2),
    );
}

#[test]
fn leaves_a_reply_that_answers_between_the_quoted_lines_whole() {
    assert_start(
        &[
            JONAS_WROTE,
            "> Can you do Tuesday?",
            "Yes, Tuesday works.",
            "",
            "> And the venue?",
            "The usual place.",
        ],
        None,
    );
}

#[test]
fn leaves_a_reply_written_under_its_quote_whole() {
    assert_start(
        &[
            "Hi,",
            "",
            JONAS_WROTE,
            "> Can you do Tuesday?",
            "",
            "Yes, Tuesday works.",
        ],
        None,
    );
}

#[test]
fn leaves_a_body_that_is_nothing_but_quote_whole() {
    assert_start(&[JONAS_WROTE, "> The team loved it."], None);
}

#[test]
fn leaves_a_forwarded_message_in_view() {
    assert_start(
        &[
            "FYI, see below.",
            "",
            "---------- Forwarded message ---------",
            "From: Jonas Aalto <jonas@example.com>",
            "Date: Wed, Nov 26, 2026 at 12:17 PM",
            "Subject: Rebrand",
            "",
            "The team loved it.",
        ],
        None,
    );
}

#[test]
fn folds_a_quote_that_holds_an_older_forward() {
    assert_start(
        &[
            "Thanks.",
            "",
            JONAS_WROTE,
            "> ---------- Forwarded message ---------",
            "> From: Priya <priya@example.com>",
        ],
        Some(2),
    );
}

#[test]
fn unpacks_a_chain_of_quotes_into_one_unquoted_message_each() {
    let text = [
        "Sounds good.",
        "",
        JONAS_WROTE,
        "> The team loved it.",
        ">",
        "> On Tue, Nov 25, 2026 at 9:14 AM Maya Lindqvist <maya@example.com> wrote:",
        "> > Round two is attached.",
        "> >",
        "> > On Mon, Nov 24, 2026 at 8:00 AM Jonas Aalto <jonas@example.com> wrote:",
        "> > > Send it over.",
    ]
    .join("\n");

    let split = split_quoted_text_chain(&text).expect("the text is split");

    let quotes: Vec<_> = split
        .quotes
        .iter()
        .map(|quote| (quote.sender.email.as_deref(), quote.text.as_str()))
        .collect();

    assert_eq!(split.reply, "Sounds good.");
    assert_eq!(
        quotes,
        [
            (Some("jonas@example.com"), "The team loved it."),
            (Some("maya@example.com"), "Round two is attached."),
            (Some("jonas@example.com"), "Send it over."),
        ]
    );
}

#[test]
fn unpacks_outlooks_header_blocks_which_quote_without_marks() {
    let text = [
        "Approved.",
        "",
        "From: Jonas Aalto <jonas@example.com>",
        "Sent: Wednesday, November 26, 2026 12:17 PM",
        "Subject: Rebrand",
        "",
        "The team loved it.",
        "",
        "From: Maya Lindqvist <maya@example.com>",
        "Sent: Tuesday, November 25, 2026 9:14 AM",
        "Subject: Rebrand",
        "",
        "Dear Jonas:",
        "Round two is attached.",
    ]
    .join("\n");

    let split = split_quoted_text_chain(&text).expect("the text is split");

    let quotes: Vec<_> = split
        .quotes
        .iter()
        .map(|quote| (quote.sender.attribution.as_deref(), quote.text.as_str()))
        .collect();

    assert_eq!(
        quotes,
        [
            (
                Some(
                    "From: Jonas Aalto <jonas@example.com> · Sent: Wednesday, November 26, 2026 12:17 PM"
                ),
                "The team loved it.",
            ),
            (
                Some(
                    "From: Maya Lindqvist <maya@example.com> · Sent: Tuesday, November 25, 2026 9:14 AM"
                ),
                "Dear Jonas:\nRound two is attached.",
            ),
        ]
    );
}

#[test]
fn keeps_a_forward_inside_a_quote_with_the_message_that_sent_it() {
    let text = [
        "Thanks.",
        "",
        JONAS_WROTE,
        "> See below.",
        ">",
        "> ---------- Forwarded message ---------",
        "> From: Priya Raman <priya@example.com>",
        "> Date: Tue, Nov 25, 2026 at 9:14 AM",
        ">",
        "> The contract is signed.",
    ]
    .join("\n");

    let split = split_quoted_text_chain(&text).expect("the text is split");

    assert_eq!(split.quotes.len(), 1);
    assert!(split.quotes[0].text.contains("The contract is signed."));
}

#[test]
fn returns_nothing_for_a_body_without_a_quote() {
    assert!(split_quoted_text_chain("Hi,\n\nJust checking in.\n\nMaya").is_none());
}

fn assert_sender(lines: &[&str], email: Option<&str>, name: Option<&str>) -> QuoteSender {
    let sender = parse_quote_sender(lines);

    assert_eq!(sender.email.as_deref(), email, "{lines:?}");
    assert_eq!(sender.name.as_deref(), name, "{lines:?}");

    sender
}

#[test]
fn reads_the_sender_of_an_attribution() {
    for (attribution, email, name) in [
        (JONAS_WROTE, Some("jonas@example.com"), Some("Jonas Aalto")),
        (
            "On Nov 26, 2026, at 12:17, Jonas Aalto <jonas@example.com> wrote:",
            Some("jonas@example.com"),
            Some("Jonas Aalto"),
        ),
        (
            "Am Mi., 26. Nov. 2026 um 12:17 Uhr schrieb Jonas Aalto <jonas@example.com>:",
            Some("jonas@example.com"),
            Some("Jonas Aalto"),
        ),
        (
            "On Wednesday, Jonas Aalto wrote:",
            None,
            Some("Jonas Aalto"),
        ),
        (
            "Le mer. 26 nov. 2026 à 12:17, Jan van der Berg <jan@example.com> a écrit :",
            Some("jan@example.com"),
            Some("Jan van der Berg"),
        ),
        (
            "On Wed, Nov 26, 2026 at 12:17 PM <jonas@example.com> wrote:",
            Some("jonas@example.com"),
            None,
        ),
    ] {
        let sender = assert_sender(&[attribution, "> hi"], email, name);

        assert_eq!(sender.attribution.as_deref(), Some(attribution));
    }
}

#[test]
fn reads_the_sender_of_an_outlook_header_block_from_its_from_field() {
    let sender = assert_sender(
        &[
            "________________________________",
            "From: Jonas Aalto <jonas@example.com>",
            "Sent: Wednesday, November 26, 2026 12:17 PM",
        ],
        Some("jonas@example.com"),
        Some("Jonas Aalto"),
    );

    assert_eq!(
        sender.attribution.as_deref(),
        Some("From: Jonas Aalto <jonas@example.com> · Sent: Wednesday, November 26, 2026 12:17 PM")
    );
}

#[test]
fn reads_a_from_field_that_names_no_address() {
    assert_sender(
        &["From: Jonas Aalto", "Sent: Wednesday, 12:17"],
        None,
        Some("Jonas Aalto"),
    );
}

#[test]
fn joins_an_attribution_wrapped_onto_a_second_line() {
    assert_sender(
        &[
            "On Wed, Nov 26, 2026 at 12:17 PM Jonas Aalto",
            "<jonas@example.com> wrote:",
        ],
        Some("jonas@example.com"),
        Some("Jonas Aalto"),
    );
}

#[test]
fn gives_a_quote_that_opens_with_no_header_no_attribution() {
    let sender = assert_sender(&["> hi", "> there"], None, None);

    assert!(sender.attribution.is_none());
}

#[test]
fn reads_a_subject_as_a_forward_by_its_first_prefix() {
    for (subject, expected) in [
        ("Fwd: Rebrand", true),
        ("FW: Rebrand", true),
        ("WG: Rebrand", true),
        ("[Clients] Fwd: Rebrand", true),
        ("Re: Fwd: Rebrand", false),
        ("Rebrand: round two feedback", false),
    ] {
        assert_eq!(is_forward_subject(subject), expected, "{subject}");
    }
}

/// Each quote is shown under the message it was matched to, so a wrong match
/// puts one person's words under another's name.
#[test]
fn matches_each_quote_to_a_message_older_than_the_last_one_matched() {
    let from = |email: Option<&str>, name: Option<&str>| QuoteSender {
        email: email.map(str::to_owned),
        name: name.map(str::to_owned),
        attribution: None,
    };

    let earlier = [
        r#""Maya Lindqvist" <maya@example.com>"#,
        "Jonas Aalto <jonas@example.com>",
        "Maya Lindqvist <Maya@Example.com>",
        "Jonas Aalto <jonas@example.com>",
    ];

    let quotes = [
        from(Some("maya@example.com"), None),
        from(None, Some("jonas aalto")),
        from(Some("priya@example.com"), Some("Jonas Aalto")),
        from(None, Some("Maya Lindqvist")),
        from(Some("maya@example.com"), None),
    ];

    assert_eq!(
        match_quoted_messages(&quotes, &earlier),
        [Some(2), Some(1), None, Some(0), None]
    );
}
