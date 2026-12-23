//! How each language writes dates and numbers.
//!
//! `data/locales.jsonl` holds the patterns Chromium's `Intl` uses in every language it comes in,
//! one language to a line. Only the line in use is read.

use std::fmt;
use std::sync::{LazyLock, OnceLock};

use jiff::civil::{Date, DateTime, Weekday};
use serde::Deserialize;

const TABLES: &str = include_str!("../../data/locales.jsonl");
const FALLBACK: &str = "en-US";

/// The languages recorded, each read the first time it is asked for.
static LOCALES: LazyLock<Vec<(&str, &str, OnceLock<Table>)>> = LazyLock::new(|| {
    TABLES
        .lines()
        .map(|line| {
            let (_, tag) = line
                .rsplit_once("\"tag\":\"")
                .expect("a language names itself");

            (tag.trim_end_matches("\"}"), line, OnceLock::new())
        })
        .collect()
});

/// A language and region Kisa can write dates in. Copying it is free.
#[derive(Clone, Copy)]
pub struct Locale {
    tag: &'static str,
    table: &'static Table,
}

impl fmt::Debug for Locale {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Locale({})", self.tag)
    }
}

impl PartialEq for Locale {
    fn eq(&self, other: &Self) -> bool {
        self.tag == other.tag
    }
}

impl Eq for Locale {}

impl Default for Locale {
    fn default() -> Self {
        Self::american_english()
    }
}

impl Locale {
    /// What text that leaves this computer is written in, such as the line above a quoted message.
    pub fn american_english() -> Self {
        Self::recorded(FALLBACK).expect("American English is recorded")
    }

    /// The first of the user's languages Kisa knows, most wanted first, else American English.
    /// Tags are BCP 47, as the system lists them (`de-CH`, `zh-Hant-HK`).
    pub fn from_languages<'a>(languages: impl IntoIterator<Item = &'a str>) -> Self {
        languages
            .into_iter()
            .find_map(Self::closest)
            .unwrap_or_default()
    }

    /// Every language recorded.
    pub fn all() -> impl Iterator<Item = Self> {
        LOCALES.iter().filter_map(|(tag, ..)| Self::recorded(tag))
    }

    /// Its BCP 47 tag, for collation.
    pub fn tag(self) -> &'static str {
        self.tag
    }

    fn recorded(tag: &str) -> Option<Self> {
        let (tag, line, table) = LOCALES
            .iter()
            .find(|(known, ..)| known.eq_ignore_ascii_case(tag))?;
        let table =
            table.get_or_init(|| serde_json::from_str(line).expect("the recorded table is valid"));

        Some(Self { tag, table })
    }

    /// The tag itself, else the recorded relative Chromium would show it in.
    fn closest(tag: &str) -> Option<Self> {
        let tag = tag.split("-u-").next()?.replace('_', "-");
        let mut subtags = tag.split('-');
        let language = subtags.next()?.to_ascii_lowercase();
        let rest: Vec<&str> = subtags.collect();
        let has = |subtag: &str| rest.iter().any(|part| part.eq_ignore_ascii_case(subtag));
        let region = rest
            .iter()
            .find(|part| part.len() == 2 || part.bytes().all(|byte| byte.is_ascii_digit()));

        let relative = match language.as_str() {
            // English follows Britain everywhere but in the United States and its neighbours.
            "en" => match region.map(|region| region.to_ascii_uppercase()).as_deref() {
                None
                | Some("US" | "CA" | "PH" | "PR" | "GU" | "VI" | "AS" | "MH" | "MP" | "UM") => {
                    "en-US"
                }
                Some(_) => "en-GB",
            },
            "es" if region.is_some_and(|region| !matches!(*region, "ES" | "GQ" | "IC" | "EA")) => {
                "es-419"
            }
            "pt" if region.is_none() || has("BR") => "pt-BR",
            "pt" => "pt-PT",
            "zh" if has("Hant") => "zh-TW",
            "zh" if !has("Hans") && (has("TW") || has("HK") || has("MO")) => "zh-TW",
            "zh" => "zh-CN",
            "no" | "nn" => "nb",
            "iw" => "he",
            "in" => "id",
            "tl" => "fil",
            _ => &language,
        };

        Self::recorded(relative)
    }

    /// A whole number with its groups separated, as `toLocaleString` writes it.
    pub fn number(self, value: u64) -> String {
        let table = self.table;
        let digits = value.to_string();
        let mut written = String::new();

        for (index, digit) in digits.bytes().enumerate() {
            let left = digits.len() - index;
            let is_grouped = digits.len() >= 3 + table.grouping.lead;
            let starts_group =
                left >= 3 && (left - 3).is_multiple_of(table.grouping.secondary) && index > 0;

            if is_grouped && starts_group {
                written.push_str(&table.grouping.separator);
            }

            written.push(table.digit(digit));
        }

        written
    }

    /// "Yesterday", "Today" or "Tomorrow", for an offset of -1, 0 or 1 days.
    pub(super) fn nearby_day(self, offset: i64) -> Option<&'static str> {
        let index = usize::try_from(offset + 1).ok()?;

        self.table.days.get(index).map(String::as_str)
    }

    pub(super) fn format(self, format: Format, at: DateTime) -> String {
        let table = self.table;
        let day = table.calendar.day(at.date());
        let hour = usize::from(at.hour().unsigned_abs());
        let mut written = String::new();

        for part in table.formats.parts(format) {
            let field = match part {
                Part::Text(text) => {
                    written.push_str(text);
                    continue;
                }
                Part::Field(field) => field,
            };
            let name = |list: usize, index: usize| table.names[list][index].as_str();

            match *field {
                Field::Weekday { names } => written.push_str(name(names, weekday(at.weekday()))),
                Field::Month { names } => written.push_str(name(names, day.month - 1)),
                Field::DayPeriod { names } => {
                    // Morning and afternoon, or a name for every hour.
                    written.push_str(name(names, hour * table.names[names].len() / 24));
                }
                Field::Day { width } => table.push_number(&mut written, day.day, width),
                Field::MonthNumber { width } => table.push_number(&mut written, day.month, width),
                Field::Year { width } => table.push_number(&mut written, day.year, width),
                Field::Hour { width } => table.push_number(&mut written, hour, width),
                Field::Hour12 { width } => {
                    table.push_number(&mut written, (hour + 11) % 12 + 1, width);
                }
                Field::Minute { width } => {
                    let minute = usize::from(at.minute().unsigned_abs());
                    table.push_number(&mut written, minute, width);
                }
            }
        }

        written
    }
}

/// Sunday first, as the recorded names are.
pub(super) fn weekday(weekday: Weekday) -> usize {
    usize::from(weekday.to_sunday_zero_offset().unsigned_abs())
}

/// The ways Kisa writes a date, named by what `Intl` was asked for.
#[derive(Clone, Copy, Debug)]
pub(super) enum Format {
    /// `dateStyle: "medium", timeStyle: "short"`
    DateTime,
    /// `dateStyle: "full", timeStyle: "short"`
    Exact,
    /// `dateStyle: "medium"`
    MediumDate,
    /// `timeStyle: "short"`
    ShortTime,
    /// `hour: "numeric", minute: "2-digit"`, which some languages pad differently.
    Time,
    Weekday,
    LongWeekday,
    MonthDay,
    LongMonthDay,
    YearDate,
    LongYearDate,
    MonthYear,
}

#[derive(Deserialize)]
struct Table {
    calendar: Calendar,
    days: [String; 3],
    digits: String,
    formats: Formats,
    grouping: Grouping,
    /// Lists of month, weekday and day period names, which fields refer to by position.
    names: Vec<Vec<String>>,
}

impl Table {
    fn digit(&self, digit: u8) -> char {
        self.digits
            .chars()
            .nth(usize::from(digit - b'0'))
            .unwrap_or(char::from(digit))
    }

    fn push_number(&self, written: &mut String, value: usize, width: usize) {
        written.extend(
            format!("{value:0width$}")
                .bytes()
                .map(|digit| self.digit(digit)),
        );
    }
}

#[derive(Deserialize)]
struct Grouping {
    /// How many digits have to stand before the first separator.
    lead: usize,
    /// The size of every group but the last, which has three digits.
    secondary: usize,
    separator: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Formats {
    date_time: Vec<Part>,
    exact: Vec<Part>,
    long_month_day: Vec<Part>,
    long_weekday: Vec<Part>,
    long_year_date: Vec<Part>,
    medium_date: Vec<Part>,
    month_day: Vec<Part>,
    month_year: Vec<Part>,
    short_time: Vec<Part>,
    time: Vec<Part>,
    weekday: Vec<Part>,
    year_date: Vec<Part>,
}

impl Formats {
    fn parts(&self, format: Format) -> &[Part] {
        match format {
            Format::DateTime => &self.date_time,
            Format::Exact => &self.exact,
            Format::MediumDate => &self.medium_date,
            Format::ShortTime => &self.short_time,
            Format::Time => &self.time,
            Format::Weekday => &self.weekday,
            Format::LongWeekday => &self.long_weekday,
            Format::MonthDay => &self.month_day,
            Format::LongMonthDay => &self.long_month_day,
            Format::YearDate => &self.year_date,
            Format::LongYearDate => &self.long_year_date,
            Format::MonthYear => &self.month_year,
        }
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Part {
    Text(String),
    Field(Field),
}

#[derive(Clone, Copy, Deserialize)]
#[serde(tag = "field", rename_all = "camelCase")]
enum Field {
    Weekday { names: usize },
    Month { names: usize },
    DayPeriod { names: usize },
    Day { width: usize },
    MonthNumber { width: usize },
    Year { width: usize },
    Hour { width: usize },
    Hour12 { width: usize },
    Minute { width: usize },
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Calendar {
    Gregory,
    Buddhist,
    Persian,
}

struct CalendarDay {
    year: usize,
    /// From 1.
    month: usize,
    day: usize,
}

impl Calendar {
    fn day(self, date: Date) -> CalendarDay {
        // Mail from before the first year does not exist.
        let year = usize::from(date.year().max(1).unsigned_abs());
        let day = CalendarDay {
            year,
            month: usize::from(date.month().unsigned_abs()),
            day: usize::from(date.day().unsigned_abs()),
        };

        match self {
            Self::Gregory => day,
            Self::Buddhist => CalendarDay {
                year: day.year + 543,
                ..day
            },
            Self::Persian => persian_day(date).unwrap_or(day),
        }
    }
}

/// ICU's arithmetic Persian calendar, a cycle of 33 years with 8 leap days. It has no year 0, so a
/// date before 622 has none here.
fn persian_day(date: Date) -> Option<CalendarDay> {
    let first_day = Date::constant(622, 3, 21);
    let days = usize::try_from(date.duration_since(first_day).as_hours() / 24).ok()?;
    let year = 1 + (33 * days + 3) / 12_053;
    let day_of_year = days - (365 * (year - 1) + (8 * year + 21) / 33);
    // Six months of 31 days, then months of 30.
    let (month, before) = if day_of_year < 216 {
        (day_of_year / 31, day_of_year / 31 * 31)
    } else {
        let month = (day_of_year - 6) / 30;
        (month, month * 30 + 6)
    };

    Some(CalendarDay {
        year,
        month: month + 1,
        day: day_of_year - before + 1,
    })
}
