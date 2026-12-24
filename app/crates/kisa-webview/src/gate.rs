//! What a message may load on Windows, where every request comes by Kisa before it is made.
//!
//! WebView2 has no rule lists. A message is served by Kisa itself, under an address that no name
//! server knows, and everything else it asks for is answered here. The policy the message is served
//! with says the same once more, so that one of the two may be wrong.

use std::cell::{Cell, RefCell};

use crate::document::Images;

/// `.invalid` is reserved for names that never exist.
const HOST: &str = "https://kisa-message.invalid/";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// Kisa's own document.
    Serve {
        html: String,
        headers: String,
    },
    Allow,
    Refuse,
}

struct Expected {
    address: String,
    html: String,
    /// The page has been let go there. It is asked about once.
    is_on_its_way: bool,
}

#[derive(Default)]
pub(crate) struct Gate {
    loads: Cell<u64>,
    expected: RefCell<Option<Expected>>,
    allows_images: Cell<bool>,
}

impl Gate {
    /// Takes the next document and returns the address to load. What was expected before is not any
    /// more.
    pub fn expect(&self, html: String, images: Images) -> String {
        let load = self.loads.get() + 1;
        self.loads.set(load);
        let address = format!("{HOST}{load}");
        self.allows_images.set(images == Images::AllowedOverHttps);
        self.expected.replace(Some(Expected {
            address: address.clone(),
            html,
            is_on_its_way: false,
        }));
        address
    }

    /// Whether the message itself may go to `url`: only where Kisa sent it, and once.
    pub fn may_go(&self, url: &str, is_redirected: bool) -> bool {
        let mut expected = self.expected.borrow_mut();

        match expected.as_mut() {
            Some(expected)
                if expected.address == url && !expected.is_on_its_way && !is_redirected =>
            {
                expected.is_on_its_way = true;
                true
            }
            _ => false,
        }
    }

    pub fn request(&self, url: &str, kind: Kind) -> Verdict {
        match kind {
            Kind::Document => {
                let expected = self
                    .expected
                    .borrow_mut()
                    .take_if(|expected| expected.is_on_its_way && expected.address == url);

                match expected {
                    Some(expected) => Verdict::Serve {
                        html: expected.html,
                        headers: headers(self.allows_images.get()),
                    },
                    None => Verdict::Refuse,
                }
            }
            _ if has_scheme(url, "data:") => Verdict::Allow,
            Kind::Image if self.allows_images.get() && has_scheme(url, "https://") => {
                Verdict::Allow
            }
            Kind::Image | Kind::Other => Verdict::Refuse,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Document,
    Image,
    Other,
}

fn has_scheme(url: &str, scheme: &str) -> bool {
    url.get(..scheme.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(scheme))
}

/// The policy alone lets a frame or a refresh connect to its address: Chromium does that as soon as
/// it is told of them, before it asks whether the page may go there. `sandbox` leaves a refresh out,
/// and the list of connections holds for what a frame connects to as well.
fn headers(allows_images: bool) -> String {
    let (images, connections) = if allows_images {
        ("data: https:", r#"("https://*:*/*");redirects=allow"#)
    } else {
        ("data:", "()")
    };

    format!(
        "Content-Type: text/html; charset=utf-8\r\n\
         Content-Security-Policy: default-src 'none'; script-src 'none'; img-src {images}; \
         font-src data:; style-src 'unsafe-inline'; form-action 'none'; frame-ancestors 'none'; \
         sandbox\r\n\
         Connection-Allowlist: {connections}\r\n\
         Referrer-Policy: no-referrer\r\n\
         X-DNS-Prefetch-Control: off\r\n\
         X-Content-Type-Options: nosniff\r\n\
         Cache-Control: no-store"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arrived(images: Images) -> Gate {
        let gate = Gate::default();
        let address = gate.expect("<p>Hello</p>".to_owned(), images);
        assert!(gate.may_go(&address, false));
        assert!(matches!(
            gate.request(&address, Kind::Document),
            Verdict::Serve { .. }
        ));
        gate
    }

    #[test]
    fn a_message_goes_only_where_kisa_sent_it_and_once() {
        let gate = Gate::default();
        let address = gate.expect("one".to_owned(), Images::Blocked);

        // Not asked for by Kisa's own load yet.
        assert_eq!(gate.request(&address, Kind::Document), Verdict::Refuse);
        assert!(!gate.may_go("https://tracker.example/", false));
        assert!(!gate.may_go(&address, true));
        assert!(gate.may_go(&address, false));
        assert!(!gate.may_go(&address, false));

        let Verdict::Serve { html, headers } = gate.request(&address, Kind::Document) else {
            panic!("the message is served");
        };
        assert_eq!(html, "one");
        assert!(headers.contains("script-src 'none'"));
        assert!(headers.contains("img-src data:;"));
        assert!(headers.contains("; sandbox\r\n"));
        assert!(headers.contains("Connection-Allowlist: ()\r\n"));
        assert!(headers.contains("Referrer-Policy: no-referrer"));
        // A refresh, or a frame with the message's own address.
        assert!(!gate.may_go(&address, false));
        assert_eq!(gate.request(&address, Kind::Document), Verdict::Refuse);
    }

    #[test]
    fn a_load_that_was_overtaken_is_not_let_through() {
        let gate = Gate::default();
        let first = gate.expect("one".to_owned(), Images::AllowedOverHttps);
        let second = gate.expect("two".to_owned(), Images::Blocked);

        assert!(!gate.may_go(&first, false));
        assert!(gate.may_go(&second, false));
        assert_eq!(gate.request(&first, Kind::Document), Verdict::Refuse);
        // Permission for images does not stay from the message before.
        assert_eq!(
            gate.request("https://images.example/a.png", Kind::Image),
            Verdict::Refuse
        );
    }

    #[test]
    fn a_message_without_permission_loads_nothing() {
        let gate = arrived(Images::Blocked);

        for url in [
            "https://tracker.example/pixel.gif",
            "http://tracker.example/pixel.gif",
            "file:///C:/Users/x/a.png",
            "\\\\server\\share\\a.png",
            "blob:https://kisa-message.invalid/1",
        ] {
            for kind in [Kind::Document, Kind::Image, Kind::Other] {
                assert_eq!(gate.request(url, kind), Verdict::Refuse, "{url}");
            }
        }

        assert_eq!(
            gate.request("data:image/png;base64,AA==", Kind::Image),
            Verdict::Allow
        );
    }

    #[test]
    fn permission_is_for_encrypted_images_only() {
        let gate = arrived(Images::AllowedOverHttps);

        assert_eq!(
            gate.request("HTTPS://images.example/a.png", Kind::Image),
            Verdict::Allow
        );
        assert_eq!(
            gate.request("http://images.example/a.png", Kind::Image),
            Verdict::Refuse
        );
        assert_eq!(
            gate.request("https://images.example/a.css", Kind::Other),
            Verdict::Refuse
        );
        assert_eq!(
            gate.request("https://images.example/", Kind::Document),
            Verdict::Refuse
        );
    }
}
