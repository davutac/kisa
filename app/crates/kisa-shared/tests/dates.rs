use jiff::tz::TimeZone;
use kisa_shared::dates::{Dates, Locale};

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
