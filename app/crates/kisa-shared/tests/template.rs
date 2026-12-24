//! Template variables against the Electron app's answers. What they give is sent to other people.

use std::collections::BTreeMap;

use jiff::tz::TimeZone;
use kisa_shared::dates::{Dates, Locale};
use kisa_shared::template::{
    VariableContext, resolve_template_text, resolve_variable, validate_template_text,
};
use serde::Deserialize;

fn dates(time_zone: &str) -> Dates {
    Dates::new(
        Locale::american_english(),
        TimeZone::get(time_zone).expect("a known time zone"),
    )
}

fn context(dates: &Dates, now: i64) -> VariableContext<'_> {
    VariableContext {
        account_email: None,
        account_name: None,
        to_email: None,
        now,
        dates,
    }
}

#[test]
fn date_patterns_give_what_date_fns_gives() {
    #[derive(Deserialize)]
    struct Fixture {
        moments: Vec<i64>,
        patterns: Vec<String>,
        results: BTreeMap<String, Vec<Vec<Option<String>>>>,
    }

    let fixture: Fixture = serde_json::from_str(include_str!("fixtures/date-patterns.json"))
        .expect("the fixture is valid");
    let mut wrong = Vec::new();

    for (time_zone, moments) in &fixture.results {
        let dates = dates(time_zone);

        for (now, expected) in fixture.moments.iter().zip(moments) {
            for (pattern, expected) in fixture.patterns.iter().zip(expected) {
                let actual =
                    resolve_variable(&format!("date:{pattern}"), &context(&dates, *now)).ok();

                if actual != *expected {
                    wrong.push(format!(
                        "{time_zone} {now} {pattern:?}: {actual:?}, not {expected:?}"
                    ));
                }
            }
        }
    }

    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fixture {
    now: i64,
    sources: Vec<Source>,
}

#[derive(Deserialize)]
struct Source {
    empty: Outcome,
    full: Outcome,
    source: String,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(untagged)]
enum Outcome {
    Text { value: String },
    Refused { message: String },
}

fn fixture() -> Fixture {
    serde_json::from_str(include_str!("fixtures/templates.json")).expect("the fixture is valid")
}

#[test]
fn templates_resolve_and_are_refused_as_before() {
    let dates = dates("UTC");
    let Fixture { now, sources, .. } = fixture();
    let full = VariableContext {
        account_email: Some("me@kisa.example"),
        account_name: Some("Me & {{date}}"),
        to_email: Some("you@kisa.example"),
        ..context(&dates, now)
    };
    let outcome = |source: &str, context: &VariableContext<'_>| match resolve_template_text(
        source, context,
    ) {
        Ok(value) => Outcome::Text { value },
        Err(error) => Outcome::Refused {
            message: error.to_string(),
        },
    };

    for Source {
        empty,
        full: expected,
        source,
    } in sources
    {
        assert_eq!(outcome(&source, &full), expected, "{source}");
        assert_eq!(outcome(&source, &context(&dates, 0)), empty, "{source}");
        assert_eq!(
            validate_template_text(&source).is_ok(),
            matches!(empty, Outcome::Text { .. }),
            "{source}"
        );
    }
}

#[test]
fn an_error_keeps_what_was_typed_out_of_logs() {
    let dates = dates("UTC");
    let error = resolve_template_text("{{private words}}", &context(&dates, 0))
        .expect_err("no such variable");

    assert!(error.to_string().contains("private words"));
    assert!(!format!("{error:?}").contains("private words"));
}
