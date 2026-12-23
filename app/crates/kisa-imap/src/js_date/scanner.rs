//! Cutting a date into numbers, words and symbols.

use std::iter::Peekable;
use std::str::Chars;

use kisa_text::whitespace::is_space;

/// V8 reads this many digits of a number, not counting zeros in front, and skips the rest.
pub(super) const MAX_DIGITS: usize = 9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Token {
    Number { value: i64, length: usize },
    Symbol(char),
    Word(Word),
    Space,
    Unknown,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Word {
    Month(i64),
    /// Hours to add to the time.
    HalfDay(i64),
    /// Hours from UTC, and whether it was written `Z`.
    Zone {
        hours: i64,
        is_z: bool,
    },
    TimeSeparator,
    Other,
}

impl Token {
    pub fn is_sign(self) -> bool {
        matches!(self, Self::Symbol('+' | '-'))
    }

    /// The number, when it has exactly `digits` digits.
    pub fn fixed(self, digits: usize) -> Option<i64> {
        match self {
            Self::Number { value, length } if length == digits => Some(value),
            _ => None,
        }
    }

    /// Two digits within `range`.
    pub fn pair(self, range: std::ops::RangeInclusive<i64>) -> Option<i64> {
        self.fixed(2).filter(|value| range.contains(value))
    }
}

pub(super) struct Scanner<'a> {
    characters: Peekable<Chars<'a>>,
    current: Token,
}

impl<'a> Scanner<'a> {
    pub fn new(text: &'a str) -> Self {
        let mut scanner = Self {
            characters: text.chars().peekable(),
            current: Token::End,
        };
        scanner.current = scanner.scan();
        scanner
    }

    pub fn peek(&self) -> Token {
        self.current
    }

    pub fn next(&mut self) -> Token {
        let next = self.scan();
        std::mem::replace(&mut self.current, next)
    }

    pub fn skip(&mut self, symbol: char) -> bool {
        let found = self.current == Token::Symbol(symbol);
        if found {
            self.next();
        }
        found
    }

    fn take_if(&mut self, matches: impl Fn(char) -> bool) -> Option<char> {
        self.characters.next_if(|character| matches(*character))
    }

    fn scan(&mut self) -> Token {
        let Some(&character) = self.characters.peek() else {
            return Token::End;
        };

        match character {
            '0'..='9' => self.scan_number(),
            ':' | '-' | '+' | '.' | ')' => {
                self.characters.next();
                Token::Symbol(character)
            }
            _ if is_letter(character) => self.scan_word(),
            '(' => {
                self.skip_parentheses();
                Token::Unknown
            }
            _ => {
                self.characters.next();
                if is_space(character) {
                    Token::Space
                } else {
                    Token::Unknown
                }
            }
        }
    }

    fn scan_number(&mut self) -> Token {
        let mut length = 0;
        let mut significant = 0;
        let mut value = 0;

        while let Some(digit) = self.take_if(|character| character.is_ascii_digit()) {
            length += 1;
            let digit = i64::from(digit as u32 - '0' as u32);

            if (significant > 0 || digit > 0) && significant < MAX_DIGITS {
                significant += 1;
                value = value * 10 + digit;
            }
        }

        Token::Number { value, length }
    }

    /// Words are told apart by their first three letters; only a month's name may go on.
    fn scan_word(&mut self) -> Token {
        let mut prefix = [' '; 3];
        let mut length = 0;

        while let Some(letter) = self.take_if(is_letter) {
            if let Some(place) = prefix.get_mut(length) {
                *place = letter.to_ascii_lowercase();
            }
            // V8 counts UTF-16 units, which only matters for telling three from more.
            length += letter.len_utf16();
        }

        let prefix: String = prefix.iter().collect();
        Token::Word(to_word(prefix.trim_end(), length))
    }

    fn skip_parentheses(&mut self) {
        let mut balance = 0;

        for character in self.characters.by_ref() {
            match character {
                '(' => balance += 1,
                ')' => balance -= 1,
                _ => {}
            }
            if balance <= 0 {
                break;
            }
        }
    }
}

fn is_letter(character: char) -> bool {
    character >= 'A' && !is_space(character)
}

fn to_word(prefix: &str, length: usize) -> Word {
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];

    if let Some(month) = (1..).zip(MONTHS).find(|(_, name)| *name == prefix) {
        return Word::Month(month.0);
    }
    if length > 3 {
        return Word::Other;
    }

    let zone = |hours| Word::Zone { hours, is_z: false };
    match prefix {
        "am" => Word::HalfDay(0),
        "pm" => Word::HalfDay(12),
        "ut" | "utc" | "gmt" => zone(0),
        "z" => Word::Zone {
            hours: 0,
            is_z: true,
        },
        "edt" => zone(-4),
        "cdt" | "est" => zone(-5),
        "cst" | "mdt" => zone(-6),
        "mst" | "pdt" => zone(-7),
        "pst" => zone(-8),
        "t" => Word::TimeSeparator,
        _ => Word::Other,
    }
}
