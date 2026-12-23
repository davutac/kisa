//! Connected accounts and what the Add account window sends to connect one.

use zeroize::Zeroizing;

use crate::ids::AccountId;
use crate::validation::{InvalidRequest, Validity, at_most, is_js_whitespace, require, utf16_len};

pub const MAX_ADDRESS_LENGTH: usize = 254;
pub const MAX_HOST_LENGTH: usize = 253;
pub const MAX_PASSWORD_LENGTH: usize = 1024;
pub const MAX_DISPLAY_NAME_LENGTH: usize = 128;

named_enum! {
    /// Whose mail service an account is on, for display. `Imap` is any server Kisa has no
    /// preset for.
    pub enum AccountProvider {
        Gmail = "gmail",
        Icloud = "icloud",
        Imap = "imap",
        Outlook = "outlook",
    }
}

/// A connected mail account as the UI sees it: never its sign-in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub account_id: AccountId,
    /// The sender name on outgoing mail; without one it goes out with the bare address.
    pub display_name: Option<String>,
    pub provider: AccountProvider,
}

impl Account {
    /// The address to show, which is the account's id.
    pub fn email(&self) -> &str {
        self.account_id.as_str()
    }
}

/// The sender name outgoing mail carries. Blank means the bare address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayName(String);

impl DisplayName {
    /// At most [`MAX_DISPLAY_NAME_LENGTH`] units, and no control characters, which would break
    /// the header it is written into.
    pub fn new(name: impl Into<String>) -> Result<Self, InvalidRequest> {
        let name = name.into();
        at_most(&name, MAX_DISPLAY_NAME_LENGTH)?;
        require(!name.chars().any(char::is_control))?;
        Ok(Self(name))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// An app password on its way from the text field it was typed into to the sealed store.
///
/// It crosses from the UI once, by value, and is wiped when dropped. It has no `Debug`, `Clone`
/// or `Serialize` so that it cannot reach a log, shared state or a file by accident; a test in
/// this file holds that.
pub struct AppPassword(Zeroizing<String>);

impl AppPassword {
    /// 1 to [`MAX_PASSWORD_LENGTH`] units without NUL or line breaks, which would end an IMAP or
    /// SMTP command early. A refused password is wiped too.
    pub fn new(password: Zeroizing<String>) -> Result<Self, InvalidRequest> {
        require(!password.is_empty())?;
        at_most(&password, MAX_PASSWORD_LENGTH)?;
        require(!password.contains(['\0', '\r', '\n']))?;
        Ok(Self(password))
    }

    /// Borrows the password for the connection that signs in, or for sealing.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

named_enum! {
    pub enum ServerSecurity {
        /// Plain connection upgraded with STARTTLS before anything is sent.
        StartTls = "starttls",
        /// TLS from the first byte.
        Tls = "tls",
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MailServer {
    pub host: String,
    pub port: u16,
    pub security: ServerSecurity,
}

impl MailServer {
    pub fn validate(&self) -> Validity {
        require(is_mail_host(&self.host) && self.port >= 1)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MailServers {
    pub imap: MailServer,
    pub smtp: MailServer,
}

/// What the Add account window sends, once, when the user signs in with an app password.
pub struct PasswordAccountSetup {
    pub email: String,
    pub name: Option<DisplayName>,
    pub password: AppPassword,
    /// Required for an address without a preset; ignored for one with a preset.
    pub servers: Option<MailServers>,
}

impl PasswordAccountSetup {
    pub fn validate(&self) -> Validity {
        require(is_mail_address(&self.email))?;
        if let Some(servers) = &self.servers {
            servers.imap.validate()?;
            servers.smtp.validate()?;
        }
        Ok(())
    }
}

/// Starts Microsoft sign-in. It carries no credential: that happens in the system browser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MicrosoftAccountSetup {
    pub email: String,
    pub name: Option<DisplayName>,
}

impl MicrosoftAccountSetup {
    pub fn validate(&self) -> Validity {
        require(is_mail_address(&self.email))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SignInMethod {
    Microsoft,
    Password,
}

/// The connected account a setup window signs in again, and how. The service decides both when
/// the window opens; the window cannot name another account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignInAgain {
    pub account_id: AccountId,
    pub method: SignInMethod,
}

/// What a setup window was opened for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetupTarget {
    /// Whether this build carries a Microsoft client id, so the window can offer the sign-in.
    pub microsoft_available: bool,
    /// `None` to add an account.
    pub sign_in_again: Option<SignInAgain>,
}

/// A plain `local@domain.tld` address.
pub fn is_mail_address(address: &str) -> bool {
    utf16_len(address) <= MAX_ADDRESS_LENGTH
        && address.split_once('@').is_some_and(|(local, domain)| {
            !local.is_empty()
                && !local
                    .chars()
                    .any(|c| matches!(c, '"' | '<' | '>') || is_js_whitespace(c))
                && domain.contains('.')
                && has_host_labels(domain)
        })
}

/// A DNS name or IPv4 address.
pub fn is_mail_host(host: &str) -> bool {
    host.len() <= MAX_HOST_LENGTH && has_host_labels(host)
}

fn has_host_labels(host: &str) -> bool {
    host.split('.').all(|label| {
        !label.is_empty()
            && label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether a type implements a trait, decided at compile time without requiring it: the
    /// inherent constant exists only where the bound holds and wins over the trait's default.
    macro_rules! implements {
        ($type:ty: $($bound:tt)+) => {{
            #[allow(dead_code)]
            trait Fallback { const HOLDS: bool = false; }
            impl<T: ?Sized> Fallback for T {}
            struct Probe<T: ?Sized>(std::marker::PhantomData<T>);
            #[allow(dead_code)]
            impl<T: ?Sized + $($bound)+> Probe<T> { const HOLDS: bool = true; }
            Probe::<$type>::HOLDS
        }};
    }

    #[test]
    fn a_password_cannot_be_printed_copied_or_stored() {
        const {
            // The probe itself works.
            assert!(implements!(String: std::fmt::Debug));
            assert!(implements!(String: Clone));
            assert!(implements!(String: serde::Serialize));

            assert!(!implements!(AppPassword: std::fmt::Debug));
            assert!(!implements!(AppPassword: std::fmt::Display));
            assert!(!implements!(AppPassword: Clone));
            assert!(!implements!(AppPassword: serde::Serialize));
            assert!(!implements!(PasswordAccountSetup: std::fmt::Debug));
            assert!(!implements!(PasswordAccountSetup: Clone));
        }
    }

    #[test]
    fn a_password_that_could_end_a_command_early_is_refused() {
        let password = |text: &str| AppPassword::new(Zeroizing::new(text.to_owned())).is_ok();

        assert!(password("abcd efgh ijkl mnop"));
        assert!(password(&"x".repeat(MAX_PASSWORD_LENGTH)));
        assert!(!password(""));
        assert!(!password(&"x".repeat(MAX_PASSWORD_LENGTH + 1)));
        for text in ["a\r\nA1 LOGOUT", "a\nb", "a\rb", "a\0b"] {
            assert!(!password(text));
        }
    }

    #[test]
    fn a_sender_name_cannot_break_out_of_its_header() {
        assert!(DisplayName::new("").is_ok());
        assert!(DisplayName::new("Zoë \u{1f600}").is_ok());
        for name in ["Ann\r\nBcc: x@example.com", "a\0", "a\u{85}b", "a\tb"] {
            assert!(DisplayName::new(name).is_err());
        }
    }

    #[test]
    fn addresses_and_hosts_hold_nothing_a_command_or_header_reads() {
        for address in ["ann@example.com", "a+b@mail.example.co", "ü@example.com"] {
            assert!(is_mail_address(address), "{address}");
        }
        for address in [
            "ann",
            "ann@localhost",
            "@example.com",
            "ann@example..com",
            "ann@example.com\r\n",
            "a nn@example.com",
            "a\u{feff}@example.com",
            "<ann@example.com>",
            "ann@bob@example.com",
        ] {
            assert!(!is_mail_address(address), "{address:?}");
        }
        assert!(!is_mail_address(&format!(
            "{}@example.com",
            "a".repeat(MAX_ADDRESS_LENGTH)
        )));

        assert!(is_mail_host("127.0.0.1"));
        assert!(is_mail_host("localhost"));
        for host in [
            "",
            "mail.example.com/",
            "mail example",
            "a..b",
            "mail.example.com:993",
        ] {
            assert!(!is_mail_host(host), "{host:?}");
        }
    }
}
