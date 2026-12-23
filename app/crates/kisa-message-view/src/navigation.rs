//! Where a message may go: nowhere. Kisa's own load is the only navigation allowed, and a pressed
//! web link is reported instead of followed.

/// What WebKit asks permission for, reduced to what the answer depends on.
#[derive(Clone, Copy)]
pub struct Request<'a> {
    pub url: &'a str,
    /// The reader pressed a link, whatever window it asked for.
    pub pressed_link: bool,
    /// It would replace the message itself, not a frame in it or a new window.
    pub replaces_message: bool,
    /// Kisa asked for a load and WebKit has not come back about it yet.
    pub load_expected: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Decision {
    Allow,
    Report(String),
    Refuse,
}

pub fn decide(request: Request<'_>) -> Decision {
    if request.pressed_link {
        return pressed(request.url);
    }

    if request.load_expected && request.replaces_message && request.url == "about:blank" {
        Decision::Allow
    } else {
        Decision::Refuse
    }
}

/// What becomes of a link the reader pressed, whether WebKit or the setup script tells of it.
pub fn pressed(url: &str) -> Decision {
    if is_web_address(url) {
        Decision::Report(url.to_owned())
    } else {
        Decision::Refuse
    }
}

fn is_web_address(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once("://") else {
        return false;
    };
    let known = scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https");

    known && !rest.is_empty() && !rest.starts_with(['/', '?', '#'])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(url: &str) -> Request<'_> {
        Request {
            url,
            pressed_link: false,
            replaces_message: true,
            load_expected: false,
        }
    }

    #[test]
    fn only_the_load_kisa_asked_for_is_allowed() {
        let own = Request {
            load_expected: true,
            ..request("about:blank")
        };
        assert_eq!(decide(own), Decision::Allow);
        // The same page again, a frame in it, and a refresh that races the load.
        assert_eq!(decide(request("about:blank")), Decision::Refuse);
        assert_eq!(
            decide(Request {
                replaces_message: false,
                ..own
            }),
            Decision::Refuse
        );
        assert_eq!(
            decide(Request {
                url: "https://tracker.example/",
                ..own
            }),
            Decision::Refuse
        );
    }

    #[test]
    fn a_pressed_web_link_is_reported_and_never_followed() {
        for url in ["https://a.example/?q=1", "HTTP://a.example"] {
            let pressed = Request {
                pressed_link: true,
                ..request(url)
            };
            assert_eq!(decide(pressed), Decision::Report(url.to_owned()));
        }
    }

    #[test]
    fn a_pressed_link_to_anything_else_does_nothing() {
        for url in [
            "about:blank",
            "about:blank#top",
            "file:///etc/hosts",
            "javascript:alert(1)",
            "data:text/html,x",
            "smb://server/share",
            "vscode://file/etc/hosts",
            "mailto:someone@example.com",
            "https://",
            "https:///path",
            "",
        ] {
            let pressed = Request {
                pressed_link: true,
                load_expected: true,
                ..request(url)
            };
            assert_eq!(decide(pressed), Decision::Refuse, "{url}");
        }
    }
}
