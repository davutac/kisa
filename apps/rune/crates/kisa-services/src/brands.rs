//! The logos that domains publish for the mail they send (BIMI).

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use kisa_contracts::SenderBrand;
use kisa_db::{Clock, Db, StoreError};
use kisa_engine::ports::{BrandQuery, SenderBrands};
use kisa_mail::Fut;
use kisa_mail::store::MessageHeader;
use kisa_net::{HttpRequest, HttpsClient, TxtResolver};
use kisa_store::brands::{CachedBrand, ResolvedBrand, read_cached_brand, save_brand};
use kisa_store::message_content::sender_authentication::{
    extract_sender_domain, gmail_authentication,
};
use regex::Regex;
use url::Url;

const MAX_LOGO_BYTES: usize = 512 * 1024;
const MAX_REDIRECTS: u8 = 2;
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(10);
const LOGO_TYPE: &str = "image/svg+xml";

/// Where domains publish logos. Asking tells the domain that its mail was opened.
pub trait BrandSource: Send + Sync {
    /// The TXT records of a name; none when it does not exist. `None` when it could not be asked.
    fn records<'a>(&'a self, name: &'a str) -> Fut<'a, Option<Vec<String>>>;

    /// A logo file, if it is an SVG image of an allowed size.
    fn download<'a>(&'a self, url: &'a str) -> Fut<'a, Option<Vec<u8>>>;
}

pub struct PublishedBrands {
    https: HttpsClient,
    resolver: TxtResolver,
}

impl PublishedBrands {
    pub fn new(https: HttpsClient) -> Self {
        Self {
            https,
            resolver: TxtResolver::system(),
        }
    }
}

impl BrandSource for PublishedBrands {
    fn records<'a>(&'a self, name: &'a str) -> Fut<'a, Option<Vec<String>>> {
        Box::pin(async { self.resolver.lookup(name).await.ok() })
    }

    fn download<'a>(&'a self, url: &'a str) -> Fut<'a, Option<Vec<u8>>> {
        Box::pin(async {
            // The address comes from the sender, so it may not lead into the user's own network.
            let request = HttpRequest::get(url)
                .header("accept", LOGO_TYPE)
                .header("accept-encoding", "identity")
                .header("user-agent", "Kisa BIMI resolver")
                .public_addresses_only()
                .follow_redirects(MAX_REDIRECTS)
                .max_bytes(MAX_LOGO_BYTES)
                .timeout(DOWNLOAD_TIMEOUT);
            let response = self.https.send(&request).await.ok()?;
            let content_type = response.header("content-type")?.split(';').next()?.trim();

            (response.status == 200 && content_type.eq_ignore_ascii_case(LOGO_TYPE))
                .then(|| response.body.to_vec())
        })
    }
}

pub struct Brands {
    clock: Clock,
    db: Db,
    source: Arc<dyn BrandSource>,
}

impl Brands {
    pub fn new(db: Db, source: Arc<dyn BrandSource>, clock: Clock) -> Self {
        Self { clock, db, source }
    }

    async fn look_up(&self, query: BrandQuery<'_>) -> Result<Option<SenderBrand>, StoreError> {
        let Some(author) = extract_sender_domain(query.from_address) else {
            return Ok(None);
        };
        let Some(selector) = published_selector(query.headers, &author) else {
            return Ok(None);
        };

        for domain in lookup_domains(&author) {
            match read_cached_brand(&self.db, &domain, &selector, (self.clock)()).await? {
                Some(CachedBrand::Available(logo)) => return Ok(Some(to_brand(domain, &logo))),
                Some(CachedBrand::Missing) => continue,
                None if !query.allow_discovery => continue,
                None => {}
            }

            match self.discover(&domain, &selector).await {
                Discovery::Unusable => return Ok(None),
                Discovery::Missing => save_brand(&self.db, &domain, &selector, None).await?,
                Discovery::Found(found) => {
                    let brand = to_brand(domain.clone(), &found.logo_data);
                    save_brand(&self.db, &domain, &selector, Some(found)).await?;

                    return Ok(Some(brand));
                }
            }
        }

        Ok(None)
    }

    /// Fetches the logo the domain itself publishes. A `BIMI-Indicator` or `BIMI-Location` header
    /// in the message is never used: Gmail does not vouch for it, and a sender who could pass one
    /// off as validated would have their picture kept as the domain's logo for every later
    /// message.
    async fn discover(&self, domain: &str, selector: &str) -> Discovery {
        let name = format!("{selector}._bimi.{domain}");
        let Some(records) = self.source.records(&name).await else {
            return Discovery::Unusable;
        };
        let mut records = records.iter().filter(|text| text.starts_with("v=BIMI1"));

        let location = match (records.next(), records.next()) {
            (None, _) => return Discovery::Missing,
            (Some(record), None) => parse_location(record),
            (Some(_), Some(_)) => None,
        };
        let Some(location) = location else {
            return Discovery::Unusable;
        };

        match self.source.download(&location.logo_url).await {
            Some(logo_data) if is_safe_logo(&logo_data) => Discovery::Found(ResolvedBrand {
                authority_url: location.authority_url,
                logo_data,
                logo_url: Some(location.logo_url),
            }),
            _ => Discovery::Unusable,
        }
    }
}

impl SenderBrands for Brands {
    fn find<'a>(&'a self, sender: BrandQuery<'a>) -> Fut<'a, Option<SenderBrand>> {
        Box::pin(async move {
            self.look_up(sender).await.unwrap_or_else(|error| {
                tracing::warn!(%error, "no sender logo");

                None
            })
        })
    }
}

enum Discovery {
    Found(ResolvedBrand),
    /// The domain says it has none, which is worth remembering.
    Missing,
    /// It could not be asked, or what it publishes cannot be used.
    Unusable,
}

#[derive(Debug, PartialEq)]
struct Location {
    authority_url: Option<String>,
    logo_url: String,
}

fn to_brand(domain: String, logo: &[u8]) -> SenderBrand {
    SenderBrand {
        domain,
        image_data_url: format!("data:{LOGO_TYPE};base64,{}", BASE64_STANDARD.encode(logo)),
    }
}

/// The name the domain's logo is published under, for a message Gmail vouches for.
fn published_selector(headers: &[MessageHeader], author: &str) -> Option<String> {
    let authentication = gmail_authentication(headers, author)?;

    if authentication.bimi_passed {
        return Some(authentication.selector);
    }

    if !authentication.has_eligible_dmarc_policy {
        return None;
    }

    let mut selectors = headers
        .iter()
        .filter(|header| header.name.eq_ignore_ascii_case("bimi-selector"));

    match (selectors.next(), selectors.next()) {
        (None, _) => Some("default".to_owned()),
        (Some(header), None) => parse_selector(&header.value),
        (Some(_), Some(_)) => None,
    }
}

fn parse_selector(value: &str) -> Option<String> {
    let mut entries = value.split(';').map(str::trim);

    if entries.next() != Some("v=BIMI1") {
        return None;
    }

    let mut entries = entries.filter(|entry| !entry.is_empty());
    let selector = entries
        .next()?
        .strip_prefix("s=")
        .filter(|selector| !selector.contains('='))?
        .trim()
        .to_lowercase();

    (entries.next().is_none() && is_valid_selector(&selector)).then_some(selector)
}

fn is_valid_selector(selector: &str) -> bool {
    let is_label = |label: &str| {
        let is_edge = |byte: Option<u8>| {
            byte.is_some_and(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        };

        label.len() <= 63
            && is_edge(label.bytes().next())
            && is_edge(label.bytes().last())
            && label
                .bytes()
                .all(|byte| byte == b'-' || is_edge(Some(byte)))
    };

    selector.len() <= 253 && selector.split('.').all(is_label)
}

/// The sender's domain, then the one its organization registered.
fn lookup_domains(author: &str) -> Vec<String> {
    let mut domains = vec![author.to_owned()];
    domains.extend(
        organizational_domain(author)
            .filter(|domain| *domain != author)
            .map(str::to_owned),
    );

    domains
}

/// Only suffixes that registries hand out count, so that everyone's page on a shared host is its
/// owner's: a logo for `someone.github.io` may be `github.io`'s.
fn organizational_domain(domain: &str) -> Option<&str> {
    let mut asked = domain;
    let suffix = loop {
        let suffix = psl::suffix(asked.as_bytes())?;

        if suffix.typ() != Some(psl::Type::Private) {
            break str::from_utf8(suffix.as_bytes()).ok()?;
        }

        let private = str::from_utf8(suffix.as_bytes()).ok()?;
        asked = &asked[asked.len() - private.len()..];
        asked = asked.split_once('.')?.1;
    };
    let owner = domain
        .strip_suffix(suffix)?
        .strip_suffix('.')?
        .rsplit('.')
        .next()?;

    Some(&domain[domain.len() - suffix.len() - owner.len() - 1..])
}

fn parse_location(record: &str) -> Option<Location> {
    let mut entries = record.split(';').map(str::trim);

    if entries.next() != Some("v=BIMI1") {
        return None;
    }

    let (mut logo, mut authority) = (None, None);

    for entry in entries.filter(|entry| !entry.is_empty()) {
        let (tag, value) = entry.split_once('=')?;

        match tag.trim() {
            "" => return None,
            "l" => logo = Some(value.trim()),
            "a" => authority = Some(value.trim()),
            _ => {}
        }
    }

    Some(Location {
        authority_url: match authority.filter(|url| !url.is_empty()) {
            Some(url) => Some(https_url(url)?),
            None => None,
        },
        logo_url: https_url(logo?)?,
    })
}

fn https_url(value: &str) -> Option<String> {
    let url = Url::parse(value).ok()?;
    let is_allowed = url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.host_str().is_some_and(|host| !host.is_empty());

    is_allowed.then(|| url.into())
}

/// Whether a file is an SVG that can neither run anything nor load anything.
fn is_safe_logo(logo: &[u8]) -> bool {
    static UNSAFE: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r#"(?i)<!doctype|<!entity|<script|<foreignObject|\son\w+\s*=|javascript:|(?:href|src)\s*=\s*["'](?:https?:|//)|url\(\s*["']?(?:https?:|//)"#,
        )
    });
    static SVG: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?i)<svg(?:\s|>)"));
    let source = String::from_utf8_lossy(logo);

    logo.len() <= MAX_LOGO_BYTES && !UNSAFE.is_match(&source) && SVG.is_match(&source)
}

pub(crate) fn pattern(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a valid pattern")
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use kisa_db::{DatabaseKey, DbOptions, system_clock};

    use super::*;

    const LOGO: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\"><path d=\"M0 0h1v1z\"/></svg>";
    const STRICT: &str = "mx.google.com; dkim=pass header.i=@stripe.com header.s=stripe-selector; dmarc=pass (p=REJECT sp=REJECT dis=NONE) header.from=stripe.com";

    fn header(name: &str, value: &str) -> MessageHeader {
        MessageHeader {
            name: name.to_owned(),
            value: value.to_owned(),
        }
    }

    fn stripe() -> Vec<MessageHeader> {
        vec![
            header("Authentication-Results", STRICT),
            header("BIMI-Selector", "v=BIMI1; s=transactional;"),
        ]
    }

    /// A network that answers one record and one logo, and remembers what it was asked.
    #[derive(Default)]
    struct Network {
        asked: Mutex<Vec<String>>,
        logo: Option<&'static [u8]>,
        records: Vec<String>,
    }

    impl Network {
        fn asked(&self) -> Vec<String> {
            self.asked.lock().expect("no panic").clone()
        }
    }

    impl BrandSource for Network {
        fn records<'a>(&'a self, name: &'a str) -> Fut<'a, Option<Vec<String>>> {
            self.asked.lock().expect("no panic").push(name.to_owned());

            Box::pin(async { Some(self.records.clone()) })
        }

        fn download<'a>(&'a self, url: &'a str) -> Fut<'a, Option<Vec<u8>>> {
            self.asked.lock().expect("no panic").push(url.to_owned());

            Box::pin(async { self.logo.map(<[u8]>::to_vec) })
        }
    }

    struct Setup {
        brands: Brands,
        network: Arc<Network>,
        _directory: tempfile::TempDir,
    }

    impl Setup {
        fn new(network: Network) -> Self {
            let directory = tempfile::tempdir().expect("a directory");
            let db = Db::open(
                DbOptions::new(directory.path().join("mail.sqlite")),
                DatabaseKey::generate().expect("a key"),
            )
            .expect("a database");
            let network = Arc::new(network);

            Self {
                brands: Brands::new(db, Arc::clone(&network) as _, system_clock()),
                network,
                _directory: directory,
            }
        }

        async fn find(&self, headers: &[MessageHeader], allow_discovery: bool) -> Option<String> {
            self.brands
                .find(BrandQuery {
                    from_address: "notifications@stripe.com",
                    headers,
                    allow_discovery,
                })
                .await
                .map(|brand| brand.domain)
        }
    }

    #[test]
    fn a_location_needs_a_secure_logo_without_credentials() {
        assert_eq!(
            parse_location(
                "v=BIMI1; l=https://cdn.example.com/brand.svg; a=https://authority.example/vmc.pem"
            ),
            Some(Location {
                authority_url: Some("https://authority.example/vmc.pem".to_owned()),
                logo_url: "https://cdn.example.com/brand.svg".to_owned(),
            })
        );
        assert_eq!(
            parse_location("v=BIMI1; l=https://cdn.example.com/brand.svg; a="),
            Some(Location {
                authority_url: None,
                logo_url: "https://cdn.example.com/brand.svg".to_owned(),
            })
        );

        for refused in [
            "v=BIMI1; l=http://cdn.example.com/brand.svg",
            "v=BIMI1; l=https://user:password@cdn.example.com/brand.svg",
            "v=BIMI1; l=https://cdn.example.com/brand.svg; a=http://authority.example/vmc.pem",
            "v=BIMI2; l=https://cdn.example.com/brand.svg",
            "v=BIMI1; a=https://authority.example/vmc.pem",
        ] {
            assert_eq!(parse_location(refused), None, "{refused}");
        }
    }

    #[test]
    fn a_selector_is_read_only_from_mail_gmail_vouches_for() {
        let with = |results: &str| {
            [
                header("Authentication-Results", results),
                header("BIMI-Selector", "v=BIMI1; s=transactional;"),
            ]
        };

        assert_eq!(
            published_selector(&stripe(), "stripe.com").as_deref(),
            Some("transactional")
        );
        assert_eq!(
            published_selector(
                &[header(
                    "Authentication-Results",
                    "mx.google.com; dkim=pass header.i=@em1.cloudflare.com header.s=scph0124; dmarc=pass (p=REJECT sp=REJECT dis=NONE) header.from=cloudflare.com",
                )],
                "em1.cloudflare.com",
            )
            .as_deref(),
            Some("default")
        );

        for refused in [
            "attacker.example; dmarc=pass (p=REJECT) header.from=stripe.com",
            "mx.google.com; dmarc=pass (p=NONE sp=NONE dis=NONE) header.from=stripe.com",
            "mx.google.com; dmarc=pass (p=QUARANTINE pct=50 dis=NONE) header.from=stripe.com",
        ] {
            assert_eq!(
                published_selector(&with(refused), "stripe.com"),
                None,
                "{refused}"
            );
        }

        let mut two = stripe();
        two.push(header("bimi-selector", "v=BIMI1; s=other"));
        assert_eq!(published_selector(&two, "stripe.com"), None);
    }

    #[test]
    fn a_selector_cannot_leave_its_place_in_the_name() {
        assert_eq!(parse_selector("v=BIMI1; s=Brand").as_deref(), Some("brand"));

        for refused in [
            "v=BIMI1; s=a b",
            "v=BIMI1; s=-a",
            "v=BIMI1; s=a..b",
            "v=BIMI1; s=a; s=b",
            "v=BIMI1; s=",
            "s=brand",
        ] {
            assert_eq!(parse_selector(refused), None, "{refused}");
        }
    }

    #[test]
    fn the_organization_is_asked_after_the_author() {
        assert_eq!(
            lookup_domains("em1.cloudflare.com"),
            ["em1.cloudflare.com", "cloudflare.com"]
        );
        assert_eq!(
            lookup_domains("mail.example.co.uk"),
            ["mail.example.co.uk", "example.co.uk"]
        );
        assert_eq!(lookup_domains("paypal.de"), ["paypal.de"]);
        assert_eq!(
            lookup_domains("someone.github.io"),
            ["someone.github.io", "github.io"]
        );
    }

    #[test]
    fn a_logo_that_could_run_or_load_something_is_refused() {
        assert!(is_safe_logo(LOGO));

        for refused in [
            "<html></html>",
            "<svg><script>1</script></svg>",
            "<svg onload = \"x()\"></svg>",
            "<!DOCTYPE svg><svg></svg>",
            "<svg><foreignObject/></svg>",
            "<svg><image href=\"https://tracker.example/x\"/></svg>",
            "<svg><image href='//tracker.example/x'/></svg>",
            "<svg><rect fill=\"url( 'https://tracker.example/x')\"/></svg>",
        ] {
            assert!(!is_safe_logo(refused.as_bytes()), "{refused}");
        }
    }

    #[tokio::test]
    async fn a_senders_domain_is_not_asked_without_consent() {
        let setup = Setup::new(Network {
            logo: Some(LOGO),
            records: vec!["v=BIMI1; l=https://cdn.example.com/brand.svg".to_owned()],
            ..Network::default()
        });

        assert_eq!(setup.find(&stripe(), false).await, None);
        assert!(setup.network.asked().is_empty());

        assert_eq!(
            setup.find(&stripe(), true).await.as_deref(),
            Some("stripe.com")
        );
        assert_eq!(
            setup.network.asked(),
            [
                "transactional._bimi.stripe.com",
                "https://cdn.example.com/brand.svg"
            ]
        );
        // Kept now, so showing it again asks nobody.
        assert_eq!(
            setup.find(&stripe(), false).await.as_deref(),
            Some("stripe.com")
        );
        assert_eq!(setup.network.asked().len(), 2);
    }

    #[tokio::test]
    async fn headers_a_sender_wrote_are_not_a_logo() {
        let setup = Setup::new(Network::default());
        let forged = [
            header(
                "Authentication-Results",
                "attacker.example; dmarc=pass header.from=stripe.com; bimi=pass header.d=stripe.com",
            ),
            header("BIMI-Indicator", "PHN2Zz48L3N2Zz4="),
        ];

        assert_eq!(setup.find(&forged, true).await, None);
        assert!(setup.network.asked().is_empty());
    }

    #[tokio::test]
    async fn an_unsafe_logo_is_neither_shown_nor_kept() {
        let setup = Setup::new(Network {
            logo: Some(b"<svg><script>1</script></svg>"),
            records: vec!["v=BIMI1; l=https://cdn.example.com/brand.svg".to_owned()],
            ..Network::default()
        });

        assert_eq!(setup.find(&stripe(), true).await, None);
        assert_eq!(setup.find(&stripe(), false).await, None);
    }
}
