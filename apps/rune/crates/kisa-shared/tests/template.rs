//! Template variables against the Electron app's answers. What they give is sent to other people.

use std::collections::BTreeMap;

use jiff::tz::TimeZone;
use kisa_contracts::{Template, TemplateInput};
use kisa_shared::dates::{Dates, Locale};
use kisa_shared::template::{
    VariableContext, resolve_template_text, resolve_variable, template_suggestions,
    validate_template_text, variable_insertions,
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
    insertions: Vec<Insertion>,
    now: i64,
    sources: Vec<Source>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Insertion {
    description: String,
    empty_preview: Option<String>,
    expression: String,
    group: String,
    label: String,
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
fn the_picker_offers_the_same_variables() {
    let dates = dates("UTC");
    let expected = fixture().insertions;
    let offered = variable_insertions();
    assert_eq!(offered.len(), expected.len());

    for (offered, expected) in offered.iter().zip(expected) {
        assert_eq!(
            (
                offered.group.label(),
                offered.label,
                offered.expression,
                offered.description
            ),
            (
                expected.group.as_str(),
                expected.label.as_str(),
                expected.expression.as_str(),
                expected.description.as_str()
            )
        );

        if let Some(empty_preview) = expected.empty_preview {
            assert_eq!(offered.preview(&context(&dates, 0)), empty_preview);
        }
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

#[test]
fn suggestions_start_with_what_was_typed() {
    let template = |id: usize, name: &str| Template {
        input: TemplateInput {
            account_id: None,
            bcc: Vec::new(),
            body: Default::default(),
            cc: Vec::new(),
            id: format!("template-{id}").try_into().expect("a valid id"),
            name: name.to_owned(),
            subject: String::new(),
            to: Vec::new(),
        },
        created_at: 0,
        updated_at: 0,
    };
    let templates: Vec<Template> = [
        "Re: order",
        "order",
        "Ordinary",
        "Zero",
        "Örder b",
        "ORDER",
        "border",
        "order 1",
        "order 2",
        "order 3",
        "order 4",
    ]
    .iter()
    .enumerate()
    .map(|(id, name)| template(id, name))
    .collect();
    let names = |query: &str| -> Vec<String> {
        template_suggestions(&templates, query, Locale::american_english())
            .iter()
            .map(|template| template.input.name.clone())
            .collect()
    };

    assert_eq!(
        names(" ORD "),
        [
            "order", "ORDER", "order 1", "order 2", "order 3", "order 4", "Ordinary", "border"
        ]
    );
    assert_eq!(names("zer"), ["Zero"]);
    assert_eq!(names("").len(), 8);
}
