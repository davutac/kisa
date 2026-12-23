//! Server settings for the accounts Kisa connects. A preset is found by the address's domain and
//! needs no network lookup; the setup window also uses one for a custom domain when the user picks
//! its provider by name, such as Gmail for Google Workspace. Any other server is typed by hand.

use kisa_contracts::{AccountProvider, MailServer, MailServers, ServerSecurity};
use kisa_text::whitespace;

const GMAIL_IMAP_HOST: &str = "imap.gmail.com";
const ICLOUD_IMAP_HOST: &str = "imap.mail.me.com";
const MICROSOFT_IMAP_HOST: &str = "outlook.office365.com";

/// A provider whose settings Kisa knows and which signs in with an app password.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MailPreset {
    Gmail,
    Icloud,
}

impl MailPreset {
    pub const ALL: [Self; 2] = [Self::Gmail, Self::Icloud];

    pub fn for_address(address: &str) -> Option<Self> {
        match address_domain(address)?.as_str() {
            "gmail.com" | "googlemail.com" => Some(Self::Gmail),
            "icloud.com" | "mac.com" | "me.com" => Some(Self::Icloud),
            _ => None,
        }
    }

    pub const fn provider(self) -> AccountProvider {
        match self {
            Self::Gmail => AccountProvider::Gmail,
            Self::Icloud => AccountProvider::Icloud,
        }
    }

    /// The provider's name as the setup window shows it.
    pub const fn title(self) -> &'static str {
        match self {
            Self::Gmail => "Gmail",
            Self::Icloud => "iCloud",
        }
    }

    /// Where the provider's users create the app password Kisa signs in with.
    pub const fn app_password_url(self) -> &'static str {
        match self {
            Self::Gmail => "https://myaccount.google.com/apppasswords",
            Self::Icloud => "https://support.apple.com/en-us/102654",
        }
    }

    pub fn servers(self) -> MailServers {
        match self {
            Self::Gmail => MailServers {
                imap: tls(GMAIL_IMAP_HOST, 993),
                smtp: tls("smtp.gmail.com", 465),
            },
            Self::Icloud => MailServers {
                imap: tls(ICLOUD_IMAP_HOST, 993),
                smtp: start_tls("smtp.mail.me.com", 587),
            },
        }
    }
}

/// Where Microsoft explains turning IMAP on for an Outlook.com mailbox.
pub const OUTLOOK_IMAP_HELP_URL: &str = "https://support.microsoft.com/en-us/office/pop-imap-and-smtp-settings-for-outlook-com-d088b986-291d-42b8-9564-9c414e2aa040";

/// Every page the setup window links to, the only ones it may open.
pub const ACCOUNT_SETUP_HELP_URLS: [&str; 3] = [
    MailPreset::Gmail.app_password_url(),
    MailPreset::Icloud.app_password_url(),
    OUTLOOK_IMAP_HELP_URL,
];

/// The lowercased domain of an address, or `None` when it has none.
pub fn address_domain(address: &str) -> Option<String> {
    let (_, domain) = address.rsplit_once('@')?;
    let domain = whitespace::trim(domain).to_lowercase();

    (!domain.is_empty()).then_some(domain)
}

/// Whether an address is in one of Microsoft's own families (Outlook.com, Hotmail, Live, MSN),
/// told by the first label of the domain so `outlook.de` and `hotmail.co.uk` count. Since
/// September 2024 they take no passwords from mail apps, only Microsoft sign-in.
pub fn is_microsoft_consumer_address(address: &str) -> bool {
    address_domain(address).is_some_and(|domain| {
        domain.split_once('.').is_some_and(|(name, _)| {
            matches!(
                name,
                "hotmail" | "live" | "msn" | "outlook" | "passport" | "windowslive"
            )
        })
    })
}

/// Microsoft's servers. Outlook.com and Microsoft 365 share one IMAP host and differ in where
/// they take outgoing mail.
pub fn microsoft_servers(address: &str) -> MailServers {
    let smtp = if is_microsoft_consumer_address(address) {
        "smtp-mail.outlook.com"
    } else {
        "smtp.office365.com"
    };

    MailServers {
        imap: tls(MICROSOFT_IMAP_HOST, 993),
        smtp: start_tls(smtp, 587),
    }
}

/// Whether a server is Microsoft's, which signs in through Microsoft only.
pub fn is_microsoft_mail_host(host: &str) -> bool {
    let host = host_name(host);

    host == MICROSOFT_IMAP_HOST || host.ends_with(".outlook.com")
}

/// Whether a server is Gmail's, which also serves Google Workspace domains.
pub fn is_google_mail_host(host: &str) -> bool {
    host_name(host) == GMAIL_IMAP_HOST
}

/// Whose service an account is on, for its icon. The stored provider comes from the address's
/// preset, so a Google Workspace or iCloud+ custom domain is stored as plain IMAP; its server
/// still says whose it is.
pub fn shown_provider(stored: AccountProvider, imap_host: &str) -> AccountProvider {
    match (stored, host_name(imap_host).as_str()) {
        (AccountProvider::Imap, GMAIL_IMAP_HOST) => AccountProvider::Gmail,
        (AccountProvider::Imap, ICLOUD_IMAP_HOST) => AccountProvider::Icloud,
        (stored, _) => stored,
    }
}

fn host_name(host: &str) -> String {
    whitespace::trim(host).to_lowercase()
}

fn tls(host: &str, port: u16) -> MailServer {
    MailServer {
        host: host.to_owned(),
        port,
        security: ServerSecurity::Tls,
    }
}

fn start_tls(host: &str, port: u16) -> MailServer {
    MailServer {
        host: host.to_owned(),
        port,
        security: ServerSecurity::StartTls,
    }
}
