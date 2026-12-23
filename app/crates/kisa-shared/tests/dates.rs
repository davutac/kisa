//! Dates against what the Electron app wrote.

use std::collections::BTreeMap;

use jiff::tz::TimeZone;
use kisa_shared::dates::{Dates, Locale};
use kisa_shared::template::{VariableContext, resolve_variable};
use serde::Deserialize;

fn dates(language: &str, time_zone: &str) -> Dates {
    let locale = Locale::from_languages([language]);
    assert_eq!(locale.tag(), language);

    Dates::new(locale, TimeZone::get(time_zone).expect("a known time zone"))
}

#[test]
fn mail_is_dated_as_before() {
    #[derive(Deserialize)]
    struct Recorded {
        cases: Vec<Case>,
        language: String,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Case {
        at: i64,
        compact: String,
        detailed: String,
        exact: String,
        heading: String,
        now: i64,
        time_zone: String,
    }

    let recorded: Vec<Recorded> = serde_json::from_str(include_str!("fixtures/mail-dates.json"))
        .expect("the fixture is valid");

    for Recorded { cases, language } in recorded {
        for case in cases {
            let dates = dates(&language, &case.time_zone);
            let (at, now) = (case.at, case.now);

            assert_eq!(
                [
                    dates.mail_date(at, now),
                    dates.detailed_mail_date(at, now),
                    dates.exact(at),
                    dates.day_heading(at, now),
                ],
                [case.compact, case.detailed, case.exact, case.heading],
                "{language} {at}"
            );
        }
    }
}

#[test]
fn every_language_writes_dates_and_numbers_as_before() {
    #[derive(Deserialize)]
    struct Fixture {
        expected: BTreeMap<String, Expected>,
        numbers: Vec<u64>,
        samples: Vec<i64>,
    }

    #[derive(Deserialize)]
    struct Expected {
        formats: BTreeMap<String, Vec<String>>,
        numbers: Vec<String>,
    }

    let fixture: Fixture =
        serde_json::from_str(include_str!("fixtures/locales.json")).expect("the fixture is valid");
    assert_eq!(Locale::all().count(), fixture.expected.len());

    for (language, expected) in &fixture.expected {
        let dates = dates(language, "UTC");
        let variable = |name: &str, now: i64| {
            resolve_variable(
                name,
                &VariableContext {
                    account_email: None,
                    account_name: None,
                    to_email: None,
                    now,
                    dates: &dates,
                },
            )
            .expect("a known variable")
        };

        for (index, at) in fixture.samples.iter().copied().enumerate() {
            for (format, actual) in [
                ("dateTime", dates.date_time(at)),
                ("dateTime", variable("datetime", at)),
                ("exact", dates.exact(at)),
                ("mediumDate", variable("date", at)),
                ("monthYear", dates.month(at)),
                ("shortTime", variable("time", at)),
                ("time", dates.time(at)),
            ] {
                assert_eq!(
                    actual, expected.formats[format][index],
                    "{language} {format}"
                );
            }
        }

        let numbers: Vec<String> = fixture
            .numbers
            .iter()
            .map(|number| dates.locale().number(*number))
            .collect();
        assert_eq!(numbers, expected.numbers, "{language}");
    }
}

#[test]
fn a_system_language_finds_its_nearest_relative() {
    for (languages, expected) in [
        (vec!["en"], "en-US"),
        (vec!["en-CA"], "en-US"),
        (vec!["en-DE"], "en-GB"),
        (vec!["de-CH"], "de"),
        (vec!["es-MX"], "es-419"),
        (vec!["es-ES"], "es"),
        (vec!["pt"], "pt-BR"),
        (vec!["pt-AO"], "pt-PT"),
        (vec!["zh-Hant-HK"], "zh-TW"),
        (vec!["zh-Hans-DE"], "zh-CN"),
        (vec!["zh_TW"], "zh-TW"),
        (vec!["nn-NO"], "nb"),
        (vec!["sr-Latn-RS"], "sr"),
        (vec!["ga-IE", "fr-FR", "de-DE"], "fr"),
        (vec!["tlh"], "en-US"),
        (vec![], "en-US"),
        (vec![""], "en-US"),
    ] {
        assert_eq!(
            Locale::from_languages(languages.iter().copied()).tag(),
            expected,
            "{languages:?}"
        );
    }
}

/// A sender writes a message's date, so any number has to come through.
#[test]
fn impossible_dates_do_not_panic() {
    for locale in Locale::all() {
        for time_zone in ["UTC", "Pacific/Kiritimati", "Pacific/Pago_Pago"] {
            let dates = Dates::new(locale, TimeZone::get(time_zone).expect("a known time zone"));

            for at in [
                i64::MIN,
                -62_200_000_000_000,
                0,
                253_500_000_000_000,
                i64::MAX,
            ] {
                assert!(!dates.exact(at).is_empty());
                assert!(!dates.mail_date(at, 0).is_empty());
                assert!(!dates.day_heading(0, at).is_empty());
            }
        }
    }
}
