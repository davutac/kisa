//! Which part of an HTML message is cut off as the earlier messages it
//! quotes, and that each is handed on as the message it was: a wrong cut
//! hides what the sender wrote, or shows it under another sender's name. The
//! messages are written out in the markup each client sends.

use html5ever::tendril::TendrilSink as _;
use kisa_html::{QuoteSender, SplitQuotedHtml, rendered_text, split_quoted_html};
use markup5ever_rcdom::{Handle, NodeData, RcDom};

const JONAS: &str = "Jonas Aalto &lt;jonas@harbor.example&gt;";
const MAYA: &str = "Maya Lindqvist &lt;maya@fernhill.example&gt;";

fn gmail_quote(attribution: &str, html: &str) -> String {
    format!(
        r#"<div><br></div><div class="gmail_quote"><div dir="ltr" class="gmail_attr">{attribution}<br></div><blockquote class="gmail_quote" style="margin:0 0 0 .8ex;border-left:1px solid #ccc;padding-left:1ex">{html}</blockquote></div>"#
    )
}

fn apple_quote(attribution: &str, html: &str) -> String {
    format!(
        r#"<div><br><div>{attribution}</div><br class="Apple-interchange-newline"><blockquote type="cite"><div>{html}</div></blockquote></div>"#
    )
}

fn outlook_fields(from: &str) -> String {
    format!(
        "<b>From:</b> {from}<br><b>Sent:</b> Monday, 09:14<br><b>To:</b> {JONAS}<br><b>Subject:</b> Rebrand: round two"
    )
}

fn outlook_web_quote(from: &str, html: &str) -> String {
    format!(
        r#"<div id="appendonsend"></div><hr style="display:inline-block;width:98%"><div id="x_divRplyFwdMsg" dir="ltr"><font face="Calibri">{}</font><div>&nbsp;</div></div>{html}"#,
        outlook_fields(from)
    )
}

fn outlook_windows_quote(from: &str, html: &str) -> String {
    format!(
        r#"<div><div style="border:none;border-top:solid #E1E1E1 1.0pt;padding:3.0pt 0cm 0cm 0cm"><p class="MsoNormal">{}</p></div></div><p class="MsoNormal">&nbsp;</p>{html}"#,
        outlook_fields(from)
    )
}

fn parse(html: &str) -> RcDom {
    html5ever::parse_document(RcDom::default(), html5ever::ParseOpts::default()).one(html)
}

fn walk(node: &Handle, visit: &mut impl FnMut(&Handle) -> bool) {
    if visit(node) {
        for child in node.children.borrow().iter() {
            walk(child, visit);
        }
    }
}

fn tag_of(node: &Handle) -> Option<String> {
    match &node.data {
        NodeData::Element { name, .. } => Some(name.local.to_string()),
        _ => None,
    }
}

/// The text a part shows, as one line, with a space where a block ends.
fn text_of(html: &str) -> String {
    let spaced = ["<br>", "</p>", "</div>", "</blockquote>"]
        .iter()
        .fold(html.to_owned(), |html, tag| {
            html.replace(tag, &format!("{tag} "))
        });

    let mut text = String::new();

    walk(&parse(&spaced).document, &mut |node| {
        if let NodeData::Text { contents } = &node.data {
            text.push_str(&contents.borrow());
        }

        !matches!(tag_of(node).as_deref(), Some("style" | "head"))
    });

    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn has_element(html: &str, tag: &str) -> bool {
    let mut found = false;

    walk(&parse(html).document, &mut |node| {
        found |= tag_of(node).as_deref() == Some(tag);
        !found
    });

    found
}

fn split(html: &str) -> SplitQuotedHtml {
    split_quoted_html(html).expect("the message is split")
}

fn sender(name: &str, email: &str, attribution: &str) -> QuoteSender {
    QuoteSender {
        email: Some(email.to_owned()),
        name: Some(name.to_owned()),
        attribution: Some(attribution.to_owned()),
    }
}

fn email_of(sender: &QuoteSender) -> &str {
    sender.email.as_deref().unwrap_or("")
}

// Compared inside `assert!`, since a sender's `Debug` output is redacted.
fn assert_sender(actual: &QuoteSender, expected: &QuoteSender) {
    assert_eq!(actual.email, expected.email);
    assert_eq!(actual.name, expected.name);
    assert_eq!(actual.attribution, expected.attribution);
}

#[test]
fn cuts_a_gmail_quote_off_and_hands_it_on_unquoted() {
    let split = split(&format!(
        r#"<div dir="ltr">Sounds good.</div>{}"#,
        gmail_quote(
            &format!("On Wed, Nov 26, 2026 at 12:17 PM {JONAS} wrote:"),
            "<p>The team loved it.</p><p>Jonas</p>"
        )
    ));

    assert_eq!(text_of(&split.html), "Sounds good.");
    assert_eq!(split.quotes.len(), 1);
    assert_eq!(text_of(&split.quotes[0].html), "The team loved it. Jonas");
    assert!(!has_element(&split.quotes[0].html, "blockquote"));
    assert_sender(
        &split.quotes[0].sender,
        &sender(
            "Jonas Aalto",
            "jonas@harbor.example",
            "On Wed, Nov 26, 2026 at 12:17 PM Jonas Aalto <jonas@harbor.example> wrote:",
        ),
    );
}

#[test]
fn cuts_an_apple_mail_quote_off_with_the_attribution_above_it() {
    let split = split(&format!(
        "<div>Sounds good.</div>{}",
        apple_quote(
            &format!("On Nov 26, 2026, at 12:17, {JONAS} wrote:"),
            "<p>The team loved it.</p>"
        )
    ));

    assert_eq!(text_of(&split.html), "Sounds good.");
    assert_eq!(text_of(&split.quotes[0].html), "The team loved it.");
    assert!(!has_element(&split.quotes[0].html, "blockquote"));
    assert_eq!(email_of(&split.quotes[0].sender), "jonas@harbor.example");
}

#[test]
fn cuts_an_outlook_on_the_web_quote_off_from_its_header_block_on() {
    let split = split(&format!(
        "<div>Approved.</div>{}",
        outlook_web_quote(MAYA, "<div>Round two is attached.</div>")
    ));

    assert_eq!(text_of(&split.html), "Approved.");
    assert_eq!(text_of(&split.quotes[0].html), "Round two is attached.");
    assert_sender(
        &split.quotes[0].sender,
        &sender(
            "Maya Lindqvist",
            "maya@fernhill.example",
            "From: Maya Lindqvist <maya@fernhill.example> · Sent: Monday, 09:14",
        ),
    );
}

#[test]
fn cuts_an_outlook_for_windows_quote_off_original_after_the_wrapper_and_all() {
    let split = split(&format!(
        r#"<p class="MsoNormal">Approved.</p>{}"#,
        outlook_windows_quote(
            MAYA,
            r#"<p class="MsoNormal">Round two is attached.</p><p class="MsoNormal">Maya</p>"#
        )
    ));

    assert_eq!(text_of(&split.html), "Approved.");
    assert_eq!(
        text_of(&split.quotes[0].html),
        "Round two is attached. Maya"
    );
    assert_eq!(email_of(&split.quotes[0].sender), "maya@fernhill.example");
}

#[test]
fn gives_every_part_the_messages_styles_wherever_they_were_written() {
    let split = split(&format!(
        r#"<html><head><meta charset="utf-8"><style>p.MsoNormal{{margin:0}}</style></head><body><p class="MsoNormal">Approved.</p><style>.late{{color:red}}</style>{}</body></html>"#,
        outlook_windows_quote(MAYA, r#"<p class="MsoNormal">Round two is attached.</p>"#)
    ));

    let quote = &split.quotes[0].html;

    for part in [&split.html, quote] {
        assert!(part.contains("p.MsoNormal{margin:0}"));
        assert!(part.contains(".late{color:red}"));
    }

    // A style right above the quote is not mistaken for the quote itself.
    assert_eq!(text_of(&split.html), "Approved.");
    assert_eq!(text_of(quote), "Round two is attached.");
}

#[test]
fn unpacks_a_chain_of_quotes_into_one_message_each_nearest_first() {
    let oldest = outlook_windows_quote(MAYA, "<p>Round two is attached.</p>");

    let middle = apple_quote(
        &format!("On Tuesday at 10:17, {JONAS} wrote:"),
        &format!("<p>This is a big step up.</p>{oldest}"),
    );

    let split = split(&format!(
        "<p>The team loved it.</p>{}",
        gmail_quote(
            &format!("On Wed, 13:17, {MAYA} wrote:"),
            &format!("<p>Good catch on the decaf.</p>{middle}")
        )
    ));

    let quotes: Vec<_> = split
        .quotes
        .iter()
        .map(|quote| (email_of(&quote.sender), text_of(&quote.html)))
        .collect();

    assert_eq!(text_of(&split.html), "The team loved it.");
    assert_eq!(
        quotes,
        [
            (
                "maya@fernhill.example",
                "Good catch on the decaf.".to_owned()
            ),
            ("jonas@harbor.example", "This is a big step up.".to_owned()),
            ("maya@fernhill.example", "Round two is attached.".to_owned()),
        ]
    );
}

#[test]
fn finds_a_quote_that_only_its_text_gives_away() {
    let split = split(&format!(
        "<div>Sounds good.<br><br>On Wed, Nov 26, 2026 at 12:17 PM {JONAS} wrote:<br>&gt; The team loved it.<br>&gt; Jonas</div>"
    ));

    assert_eq!(text_of(&split.html), "Sounds good.");
    assert_eq!(text_of(&split.quotes[0].html), "The team loved it. Jonas");
    assert_eq!(email_of(&split.quotes[0].sender), "jonas@harbor.example");
}

#[test]
fn keeps_the_lines_of_a_quote_cut_out_of_preformatted_text() {
    let split = split(&format!(
        "<pre>Sounds good.\n\nOn Wed, Nov 26, 2026 at 12:17 PM {JONAS} wrote:\n&gt; The team loved it.\n&gt; Jonas</pre>"
    ));

    let quote = &split.quotes[0].html;

    assert_eq!(text_of(&split.html), "Sounds good.");
    assert!(has_element(quote, "pre"));
    assert!(quote.contains("The team loved it.\nJonas"));
}

#[test]
fn takes_one_header_off_a_quote_and_nothing_that_follows_it() {
    let split = split(&format!(
        "<p>Approved.</p>{}",
        outlook_windows_quote(MAYA, "<p>Update: the printer called.</p><p>Maya</p>")
    ));

    assert_eq!(
        text_of(&split.quotes[0].html),
        "Update: the printer called. Maya"
    );
}

#[test]
fn leaves_the_attribution_of_what_a_quoted_message_itself_quoted() {
    let bottom_posted = r#"<div class="moz-cite-prefix">On 25.11.2026 09:14, Maya Lindqvist wrote:</div><blockquote type="cite"><p>Can you do Tuesday?</p></blockquote><p>Yes, Tuesday works.</p>"#;

    let split = split(&format!(
        "<p>Great.</p>{}",
        gmail_quote(
            &format!("On Wed, Nov 26, 2026 at 12:17 PM {JONAS} wrote:"),
            bottom_posted
        )
    ));

    assert_eq!(split.quotes.len(), 1);
    assert_eq!(
        text_of(&split.quotes[0].html),
        "On 25.11.2026 09:14, Maya Lindqvist wrote: Can you do Tuesday? Yes, Tuesday works."
    );
    assert!(has_element(&split.quotes[0].html, "blockquote"));
}

#[test]
fn gives_a_quote_of_a_message_that_said_nothing_no_part() {
    let split = split(&format!(
        "<p>Hello?</p>{}",
        gmail_quote(
            &format!("On Wed, Nov 26, 2026 at 12:17 PM {JONAS} wrote:"),
            "<br>"
        )
    ));

    assert_eq!(text_of(&split.html), "Hello?");
    assert!(split.quotes.is_empty());
}

#[test]
fn returns_the_whole_message_as_text_for_copying() {
    let split = split(&format!(
        "<p>Sounds good.</p>{}",
        gmail_quote(
            &format!("On Wed, 13:17, {MAYA} wrote:"),
            "<p>Good catch.</p>"
        )
    ));

    assert_eq!(
        split.text,
        "Sounds good.\nOn Wed, 13:17, Maya Lindqvist <maya@fernhill.example> wrote:\nGood catch."
    );
}

#[test]
fn leaves_a_message_whole_when_its_quote_must_stay_in_view() {
    let cases = [
        (
            "answers written between the quoted paragraphs",
            format!(
                r#"<p>See my answers below.</p><div class="gmail_quote"><div class="gmail_attr">On Wed, 13:17, {MAYA} wrote:<br></div><blockquote class="gmail_quote"><p>Can you do Tuesday?</p></blockquote><div>Yes, Tuesday works.</div><blockquote class="gmail_quote"><p>And the venue?</p></blockquote><div>The usual place.</div></div>"#
            ),
        ),
        (
            "a reply written above and under its quote",
            r#"<p>Two things.</p><div class="moz-cite-prefix">On 26.11.2026 12:17, Jonas Aalto wrote:</div><blockquote type="cite"><p>Can you do Tuesday?</p></blockquote><p>Yes, Tuesday works.</p>"#.to_owned(),
        ),
        (
            "a reply under a blockquote no client marked",
            format!(
                "<p>Two things.</p><p>On Wed, 13:17, {MAYA} wrote:</p><blockquote><p>Can you do Tuesday?</p></blockquote><p>Yes, Tuesday works.</p>"
            ),
        ),
        (
            "a reply written under its quote",
            r#"<div class="moz-cite-prefix">On 26.11.2026 12:17, Jonas Aalto wrote:</div><blockquote type="cite"><p>Can you do Tuesday?</p></blockquote><p>Yes, Tuesday works.</p>"#.to_owned(),
        ),
        (
            "nothing but a quote",
            gmail_quote(
                &format!("On Wed, 13:17, {MAYA} wrote:"),
                "<p>Good catch.</p>",
            ),
        ),
        (
            "a forwarded message",
            r#"<div dir="ltr">FYI, see below.</div><br><div class="gmail_quote"><div dir="ltr" class="gmail_attr">---------- Forwarded message ---------<br>From: <strong>Jonas Aalto</strong> &lt;jonas@harbor.example&gt;<br>Date: Wed, Nov 26, 2026 at 12:17 PM<br>Subject: Rebrand<br></div><br><p>The team loved it.</p></div>"#.to_owned(),
        ),
        (
            "no quote at all",
            "<p>Hi,</p><p>Just checking in.</p><p>Maya</p>".to_owned(),
        ),
    ];

    for (case, html) in cases {
        assert!(split_quoted_html(&html).is_none(), "{case}");
    }
}

/// A message past the parser's bounds is shown whole. Without them each of
/// these holds a thread for many seconds, and the first ends the process.
#[test]
fn gives_up_on_a_message_built_to_overwork_the_parser() {
    let quote = gmail_quote("On Wed, Jonas Aalto wrote:", "<p>Hi</p>");

    let attributes: String = (0..90_000).map(|index| format!("a{index} ")).collect();

    let formatting: String = (0..400).map(|index| format!("<b a={index}>")).collect();

    let cases = [
        format!("<p>x</p>{}{quote}", "<div>".repeat(150_000)),
        format!("<p {attributes}>x</p>{quote}"),
        format!("<p>{formatting}{}{quote}", "</p><p>x".repeat(100_000)),
        format!("{}{quote}", "<template>".repeat(90_000)),
    ];

    for html in cases {
        assert!(split_quoted_html(&html).is_none());
    }
}

#[test]
fn quoted_text_and_senders_stay_out_of_debug_output() {
    let split = split(&format!(
        "<p>Sounds good.</p>{}",
        gmail_quote(
            &format!("On Wed, 13:17, {MAYA} wrote:"),
            "<p>Good catch.</p>"
        )
    ));

    let debug = format!("{split:?}");

    for private in ["Sounds", "Maya", "maya@", "Good catch"] {
        assert!(!debug.contains(private), "{debug}");
    }
}

#[test]
fn a_message_no_page_can_show_is_read_whole_as_text() {
    let html = "<head><title>No</title><style>p{}</style></head><p>One <b>two</b></p><!-- no -->\
                <ul><li>Three</li><li>Four</li></ul>five<br>six &lt;seven&gt;<script>no()</script>";

    assert_eq!(
        rendered_text(html).as_deref(),
        Some("One two\nThree\nFour\nfive\nsix <seven>")
    );
}
