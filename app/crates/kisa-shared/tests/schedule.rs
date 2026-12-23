//! Scheduling against the Electron app's answers. A wrong one sends mail at the wrong hour.

use jiff::civil::date;
use jiff::tz::TimeZone;
use kisa_shared::schedule::{SchedulePreset, initial_custom_schedule, resolve_schedule_time};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Case {
    initial: i64,
    now: i64,
    presets: Vec<Preset>,
    resolved: Vec<Resolved>,
    time_zone: String,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Preset {
    label: String,
    scheduled_at: i64,
}

#[derive(Deserialize)]
struct Resolved {
    day: (i16, i8, i8),
    result: Outcome,
    time: String,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
enum Outcome {
    At { scheduled_at: i64 },
    Refused { error: String },
}

#[test]
fn times_are_chosen_and_refused_as_before() {
    let cases: Vec<Case> =
        serde_json::from_str(include_str!("fixtures/schedule.json")).expect("the fixture is valid");

    for case in cases {
        let time_zone = TimeZone::get(&case.time_zone).expect("a known time zone");
        let name = format!("{} {}", case.time_zone, case.now);
        let presets: Vec<Preset> = SchedulePreset::ALL
            .iter()
            .map(|preset| Preset {
                label: preset.label().to_owned(),
                scheduled_at: preset.scheduled_at(case.now, &time_zone),
            })
            .collect();
        let initial = initial_custom_schedule(case.now, &time_zone);

        assert_eq!(presets, case.presets, "{name}");
        assert_eq!(initial, case.initial, "{name}");

        for Resolved { day, result, time } in case.resolved {
            let (year, month, day) = day;
            let resolved =
                resolve_schedule_time(Some(date(year, month, day)), &time, case.now, &time_zone);
            let actual = match resolved {
                Ok(scheduled_at) => Outcome::At { scheduled_at },
                Err(error) => Outcome::Refused {
                    error: error.to_string(),
                },
            };

            assert_eq!(actual, result, "{name} {year}-{month}-{day} {time}");
        }
    }
}

#[test]
fn a_missing_day_or_a_malformed_time_is_refused() {
    let resolve =
        |day, time| resolve_schedule_time(day, time, 0, &TimeZone::UTC).map_err(|e| e.to_string());
    let day = Some(date(2026, 12, 5));

    assert_eq!(resolve(None, "12:00"), Err("Choose a date".to_owned()));

    for time in [
        "", "24:00", "12:60", "1:00", "12:0", "12:00:00", "+1:00", "12:00 ", "１2:00",
    ] {
        assert_eq!(
            resolve(day, time),
            Err("Choose a valid time".to_owned()),
            "{time:?}"
        );
    }
}
