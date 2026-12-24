//! What a server says it can do, in its reply to EHLO.

use crate::reply::Reply;

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Capabilities {
    pub(crate) pipelining: bool,
    pub(crate) size: bool,
    pub(crate) smtp_utf8: bool,
    pub(crate) auth_plain: bool,
    pub(crate) auth_login: bool,
}

impl Capabilities {
    pub(crate) fn read(reply: &Reply) -> Self {
        let mut capabilities = Self::default();
        // The first line greets.
        for text in reply.texts().skip(1) {
            // Some old servers write "AUTH=LOGIN".
            let mut words = text.split([' ', '\t', '=']).filter(|word| !word.is_empty());
            let keyword = words.next().unwrap_or_default().to_ascii_uppercase();
            match keyword.as_str() {
                "PIPELINING" => capabilities.pipelining = true,
                "SIZE" => capabilities.size = true,
                "SMTPUTF8" => capabilities.smtp_utf8 = true,
                "AUTH" => {
                    for mechanism in words {
                        capabilities.auth_plain |= mechanism.eq_ignore_ascii_case("PLAIN");
                        capabilities.auth_login |= mechanism.eq_ignore_ascii_case("LOGIN");
                    }
                }
                _ => {}
            }
        }
        capabilities
    }
}
