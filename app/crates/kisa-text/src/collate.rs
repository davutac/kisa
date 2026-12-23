//! `String.prototype.localeCompare` and `Intl.Collator`, from the same CLDR collation data.

use std::cmp::Ordering;
use std::sync::LazyLock;

use icu_collator::options::{CollatorOptions, Strength};
use icu_collator::preferences::CollationNumericOrdering;
use icu_collator::{CollatorBorrowed, CollatorPreferences};
use icu_locale_core::Locale;

/// Which differences count, named as in `Intl.Collator`'s `sensitivity`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Sensitivity {
    /// Only base letters: `a`, `A` and `á` are equal.
    Base,
    /// Accents, case and width too. JavaScript's default.
    Variant,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CollationOptions {
    pub sensitivity: Sensitivity,
    /// Compares runs of digits by value, so `9` comes before `10`.
    pub numeric: bool,
}

impl Default for CollationOptions {
    fn default() -> Self {
        Self {
            sensitivity: Sensitivity::Variant,
            numeric: false,
        }
    }
}

/// An `Intl.Collator`. Building one looks up locale data, so keep it for a whole sort.
pub struct Collation(CollatorBorrowed<'static>);

impl Collation {
    /// Orders text as readers of `locale` expect. A tag that is not a well-formed locale gets the
    /// root order, which is also the English one.
    pub fn new(locale: &str, options: CollationOptions) -> Self {
        let locale = Locale::try_from_str(locale).unwrap_or(Locale::UNKNOWN);
        let mut preferences = CollatorPreferences::from(&locale);

        // `Intl` lets this option override the locale's own `-u-kn` keyword only when it is given.
        if options.numeric {
            preferences.numeric_ordering = Some(CollationNumericOrdering::True);
        }

        let mut resolved = CollatorOptions::default();
        resolved.strength = Some(match options.sensitivity {
            Sensitivity::Base => Strength::Primary,
            Sensitivity::Variant => Strength::Tertiary,
        });

        Self(
            CollatorBorrowed::try_new(preferences, resolved)
                .expect("collation data is compiled into the crate for every locale"),
        )
    }

    pub fn compare(&self, left: &str, right: &str) -> Ordering {
        self.0.compare(left, right)
    }
}

/// `left.localeCompare(right)` in the root (and English) order.
///
/// Texts that differ only in how their accents are encoded are equal here, so a sort that must be
/// total needs a further tie-break.
pub fn locale_compare(left: &str, right: &str) -> Ordering {
    static ROOT: LazyLock<Collation> =
        LazyLock::new(|| Collation::new("und", CollationOptions::default()));

    ROOT.compare(left, right)
}
