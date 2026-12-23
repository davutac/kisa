//! Text rules that must match the TypeScript app: UTF-16 lengths, collation, entities, addresses, one-time codes.
//!
//! Almost everything here reads text a sender wrote. Matching uses the `regex` crate, which has no
//! backtracking, plus boundary checks written by hand where JavaScript used a lookaround.

pub mod address;
pub mod address_match;
pub mod body_code;
pub mod collate;
pub mod entities;
pub mod filename;
pub mod html_text;
pub mod one_time_code;
pub mod otp;
pub mod preview;
pub mod reply_recipients;
pub mod search_match;
pub mod utf16;
pub mod whitespace;

mod pattern;
mod structured_field;
