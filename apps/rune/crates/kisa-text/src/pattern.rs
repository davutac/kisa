//! Building blocks for patterns that must read text the way JavaScript's `/u` patterns do.

use regex::Regex;

/// What JavaScript's `\s` matches, for use inside a character class. The `regex` crate's own `\s`
/// has U+0085 and lacks U+FEFF.
macro_rules! space {
    () => {
        r"\t\n\x0B\x0C\r \x{A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}\x{FEFF}"
    };
}

/// What JavaScript's `\w` matches under `/iu`, for use inside a character class. The last two are
/// the long s and the Kelvin sign, which fold to `s` and `k`. A `\b` next to a word character is
/// "the text ends here, or a character outside this class follows".
macro_rules! word {
    () => {
        r"0-9A-Za-z_\x{17F}\x{212A}"
    };
}

pub(crate) use {space, word};

/// Compiles a pattern written in this crate; tests reach every one of them.
pub(crate) fn compile(source: &str) -> Regex {
    Regex::new(source).expect("a pattern built into kisa-text compiles")
}
