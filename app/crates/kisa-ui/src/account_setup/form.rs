//! What the form holds, what it still needs, and what it sends: the rules of
//! `account-setup/account-setup-form.ts`, in its order.
//!
//! The password is deliberately not here. The form is told only whether one was
//! typed; [`AccountSetup`](super::AccountSetup) moves the password itself from
//! its field into the request.

use kisa_contracts::{
    AccountProvider, DisplayName, InvalidRequest, MAX_DISPLAY_NAME_LENGTH, MailServer, MailServers,
    MicrosoftAccountSetup, ServerSecurity, SignInAgain, SignInMethod, is_mail_address,
    is_mail_host, utf16_len,
};
use kisa_shared::mail_servers::{
    MailPreset, is_microsoft_consumer_address, is_microsoft_mail_host,
};
use kisa_text::whitespace::trim;
use rune::TextEdit;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Imap,
    Smtp,
}

impl Side {
    const fn default_port(self, security: ServerSecurity) -> &'static str {
        match (self, security) {
            (Self::Imap, ServerSecurity::StartTls) => "143",
            (Self::Imap, ServerSecurity::Tls) => "993",
            (Self::Smtp, ServerSecurity::StartTls) => "587",
            (Self::Smtp, ServerSecurity::Tls) => "465",
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Imap => "incoming",
            Self::Smtp => "outgoing",
        }
    }

    pub const fn host_field(self) -> Field {
        match self {
            Self::Imap => Field::ImapHost,
            Self::Smtp => Field::SmtpHost,
        }
    }

    pub const fn port_field(self) -> Field {
        match self {
            Self::Imap => Field::ImapPort,
            Self::Smtp => Field::SmtpPort,
        }
    }
}

/// One server as it is typed.
pub struct ServerFields {
    side: Side,
    pub host: TextEdit,
    pub port: TextEdit,
    pub security: ServerSecurity,
}

impl ServerFields {
    fn new(side: Side, security: ServerSecurity) -> Self {
        Self {
            side,
            host: TextEdit::new(""),
            port: TextEdit::new(side.default_port(security)),
            security,
        }
    }

    /// Switching security moves a port that still holds the old default to the
    /// new one, so the usual pairs (993 TLS, 587 STARTTLS) follow the choice.
    pub fn choose_security(&mut self, security: ServerSecurity) {
        if self.port.text == self.side.default_port(self.security) {
            kisa_kit::ui::input::put_text(&mut self.port, self.side.default_port(security));
        }
        self.security = security;
    }

    /// One to five digits that make a port, spaces around them aside.
    fn port_number(&self) -> Option<u16> {
        let digits = trim(&self.port.text);
        let plain = (1..=5).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit());
        plain
            .then(|| digits.parse().ok())
            .flatten()
            .filter(|port| *port >= 1)
    }

    fn problem(&self) -> Option<Problem> {
        let name = self.side.name();
        if !is_mail_host(trim(&self.host.text)) {
            return Some(Problem::new(
                self.side.host_field(),
                format!("Enter the {name} server's host name."),
            ));
        }
        if self.port_number().is_none() {
            return Some(Problem::new(
                self.side.port_field(),
                format!("Enter the {name} server's port, from 1 to 65535."),
            ));
        }
        None
    }

    fn to_server(&self) -> Result<MailServer, InvalidRequest> {
        Ok(MailServer {
            host: trim(&self.host.text).to_owned(),
            port: self.port_number().ok_or(InvalidRequest)?,
            security: self.security,
        })
    }
}

/// What the form asks for, decided by the provider alone so that it keeps its
/// shape while the address is typed. An address of another provider is a
/// problem to report, not a change of form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Other: servers typed by hand.
    Manual,
    /// Outlook: sign in through Microsoft in the browser, with no password or
    /// servers. A `consumer` address is one of the Outlook.com family, which has
    /// IMAP off by default; any other is Microsoft 365's.
    Microsoft { consumer: bool },
    /// Gmail or Apple: the provider's own servers. An `own` address is on the
    /// provider's own domain, whose servers the engine applies itself; any other
    /// is a custom domain the user picked the provider for.
    Preset { preset: MailPreset, own: bool },
}

impl Mode {
    pub fn of(provider: AccountProvider, email: &str) -> Self {
        let address = trim(email);
        let preset = match provider {
            AccountProvider::Imap => return Self::Manual,
            AccountProvider::Outlook => {
                return Self::Microsoft {
                    consumer: is_mail_address(address) && is_microsoft_consumer_address(address),
                };
            }
            AccountProvider::Gmail => MailPreset::Gmail,
            AccountProvider::Icloud => MailPreset::Icloud,
        };
        Self::Preset {
            preset,
            own: is_mail_address(address) && MailPreset::for_address(address) == Some(preset),
        }
    }

    pub const fn method(self) -> SignInMethod {
        match self {
            Self::Microsoft { .. } => SignInMethod::Microsoft,
            Self::Manual | Self::Preset { .. } => SignInMethod::Password,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Name,
    Email,
    Password,
    ImapHost,
    ImapPort,
    SmtpHost,
    SmtpPort,
}

impl Field {
    /// The key of its editor, by which it takes the focus.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Name => "account-name",
            Self::Email => "account-email",
            Self::Password => "account-password",
            Self::ImapHost => "account-imap-host",
            Self::ImapPort => "account-imap-port",
            Self::SmtpHost => "account-smtp-host",
            Self::SmtpPort => "account-smtp-port",
        }
    }
}

/// The first thing to fix before the form can be sent.
#[derive(Debug, PartialEq, Eq)]
pub struct Problem {
    pub field: Field,
    pub message: String,
}

impl Problem {
    fn new(field: Field, message: impl Into<String>) -> Self {
        Self {
            field,
            message: message.into(),
        }
    }
}

/// What the setup window calls each provider, on its first step.
pub const fn provider_name(provider: AccountProvider) -> &'static str {
    match provider {
        AccountProvider::Gmail => "Gmail",
        AccountProvider::Icloud => "Apple",
        AccountProvider::Imap => "Other",
        AccountProvider::Outlook => "Outlook",
    }
}

/// The named provider an address belongs to, by its domain alone.
fn address_owner(address: &str) -> Option<AccountProvider> {
    MailPreset::for_address(address)
        .map(MailPreset::provider)
        .or_else(|| is_microsoft_consumer_address(address).then_some(AccountProvider::Outlook))
}

/// An address the picked provider cannot sign in. The engine takes a preset
/// address's own servers whatever the window sends, so a Gmail address under
/// Apple or Other would quietly sign in to Google; it is refused here instead,
/// naming the provider to pick. Apple takes only its own domains, the only ones
/// Kisa has checked against Apple's servers; an iCloud+ custom domain goes
/// through Other, where its servers are typed and checked.
fn provider_mismatch(provider: AccountProvider, address: &str) -> Option<Problem> {
    let owner = address_owner(address);
    if let Some(owner) = owner.filter(|owner| *owner != provider) {
        let whose = match owner {
            AccountProvider::Gmail => "a Gmail",
            AccountProvider::Icloud => "an iCloud",
            AccountProvider::Outlook | AccountProvider::Imap => "a Microsoft",
        };
        let name = provider_name(owner);
        return Some(Problem::new(
            Field::Email,
            format!("This is {whose} address. Go back and choose {name}."),
        ));
    }
    (provider == AccountProvider::Icloud && owner.is_none()).then(|| {
        Problem::new(
            Field::Email,
            "Enter an iCloud address, such as name@icloud.com. For another domain, go back and choose Other.",
        )
    })
}

fn name_problem(name: &str) -> Option<Problem> {
    let name = trim(name);
    if utf16_len(name) > MAX_DISPLAY_NAME_LENGTH {
        return Some(Problem::new(
            Field::Name,
            format!("Keep the name to {MAX_DISPLAY_NAME_LENGTH} characters or fewer."),
        ));
    }
    // They would break the From header the engine writes the name into.
    name.chars()
        .any(char::is_control)
        .then(|| Problem::new(Field::Name, "Remove tabs and line breaks from the name."))
}

pub struct Form {
    /// The sender name outgoing mail carries; optional.
    pub name: TextEdit,
    pub email: TextEdit,
    pub imap: ServerFields,
    pub smtp: ServerFields,
}

impl Form {
    pub fn new() -> Self {
        Self {
            name: TextEdit::new(""),
            email: TextEdit::new(""),
            imap: ServerFields::new(Side::Imap, ServerSecurity::Tls),
            smtp: ServerFields::new(Side::Smtp, ServerSecurity::StartTls),
        }
    }

    /// The form for signing in again: the address is the account's.
    pub fn sign_in_again(account: &SignInAgain) -> Self {
        Self {
            email: TextEdit::new(account.account_id.as_str()),
            ..Self::new()
        }
    }

    pub fn server(&self, side: Side) -> &ServerFields {
        match side {
            Side::Imap => &self.imap,
            Side::Smtp => &self.smtp,
        }
    }

    pub fn server_mut(&mut self, side: Side) -> &mut ServerFields {
        match side {
            Side::Imap => &mut self.imap,
            Side::Smtp => &mut self.smtp,
        }
    }

    /// The first thing to fix, in reading order.
    pub fn problem(&self, provider: AccountProvider, has_password: bool) -> Option<Problem> {
        if let Some(problem) = name_problem(&self.name.text) {
            return Some(problem);
        }
        let address = trim(&self.email.text);
        if !is_mail_address(address) {
            return Some(Problem::new(Field::Email, "Enter your email address."));
        }
        if let Some(problem) = provider_mismatch(provider, address) {
            return Some(problem);
        }
        // Microsoft takes the password in the browser; this window asks for none.
        if provider == AccountProvider::Outlook {
            return None;
        }
        if !has_password {
            return Some(Problem::new(Field::Password, "Enter the app password."));
        }
        if provider != AccountProvider::Imap {
            return None;
        }
        self.imap
            .problem()
            .or_else(|| self.smtp.problem())
            .or_else(|| {
                is_microsoft_mail_host(&self.imap.host.text).then(|| {
                    Problem::new(
                        Field::ImapHost,
                        "Microsoft’s servers take no passwords. Go back and choose Outlook.",
                    )
                })
            })
    }

    pub fn address(&self) -> String {
        trim(&self.email.text).to_owned()
    }

    /// The trimmed sender name, or `None` when left blank.
    pub fn display_name(&self) -> Result<Option<DisplayName>, InvalidRequest> {
        match trim(&self.name.text) {
            "" => Ok(None),
            name => DisplayName::new(name).map(Some),
        }
    }

    /// The servers to send: Other's typed ones, or the picked provider's for a
    /// custom domain, which the engine checks as if they were typed. None for an
    /// address's own preset, whose settings the engine applies itself.
    pub fn servers(
        &self,
        provider: AccountProvider,
    ) -> Result<Option<MailServers>, InvalidRequest> {
        Ok(match Mode::of(provider, &self.email.text) {
            Mode::Manual => Some(MailServers {
                imap: self.imap.to_server()?,
                smtp: self.smtp.to_server()?,
            }),
            Mode::Preset { preset, own: false } => Some(preset.servers()),
            Mode::Preset { own: true, .. } | Mode::Microsoft { .. } => None,
        })
    }

    pub fn microsoft(&self) -> Result<MicrosoftAccountSetup, InvalidRequest> {
        Ok(MicrosoftAccountSetup {
            email: self.address(),
            name: self.display_name()?,
        })
    }
}

/// The provider whose form signs an account in again. How the account signs in
/// picks it: Microsoft is Outlook, and a password account is its address's
/// preset, for the preset's wording, or Other, whose servers are never shown.
pub fn provider_again(account: &SignInAgain) -> AccountProvider {
    match account.method {
        SignInMethod::Microsoft => AccountProvider::Outlook,
        SignInMethod::Password => MailPreset::for_address(account.account_id.as_str())
            .map_or(AccountProvider::Imap, MailPreset::provider),
    }
}

/// What signing in again still needs. Only the password: the account keeps its
/// name and servers, which this window neither shows nor sends.
pub fn problem_again(account: &SignInAgain, has_password: bool) -> Option<Problem> {
    (account.method == SignInMethod::Password && !has_password)
        .then(|| Problem::new(Field::Password, "Enter the new app password."))
}
