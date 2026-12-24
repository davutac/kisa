//! The rule lists that keep a message off the network.
//!
//! WebKit applies them in the process that makes the request, before a connection is opened, and
//! page content cannot change them. Rules run in order, and a later one may undo what an earlier
//! one decided.

use crate::document::Images;

/// Blocks everything, then lets back in what is already inside the document. The last rule keeps
/// cookies off whatever a list lets through.
const BLOCKED: &str = r#"[
  {"trigger": {"url-filter": ".*"}, "action": {"type": "block"}},
  {"trigger": {"url-filter": "^data:", "url-filter-is-case-sensitive": false, "resource-type": ["image", "font"]}, "action": {"type": "ignore-previous-rules"}},
  {"trigger": {"url-filter": ".*"}, "action": {"type": "block-cookies"}}
]"#;

/// The same, and images over HTTPS. A plain `http:` address stays blocked, so a message cannot
/// reach a router or another device on the reader's network.
const HTTPS_IMAGES: &str = r#"[
  {"trigger": {"url-filter": ".*"}, "action": {"type": "block"}},
  {"trigger": {"url-filter": "^data:", "url-filter-is-case-sensitive": false, "resource-type": ["image", "font"]}, "action": {"type": "ignore-previous-rules"}},
  {"trigger": {"url-filter": "^https://", "url-filter-is-case-sensitive": false, "resource-type": ["image"]}, "action": {"type": "ignore-previous-rules"}},
  {"trigger": {"url-filter": ".*"}, "action": {"type": "block-cookies"}}
]"#;

/// The WebKit content rule list for `images`. Public so that the live checks can prove the rules
/// themselves in a page without any other protection.
pub fn content_rules(images: Images) -> &'static str {
    match images {
        Images::Blocked => BLOCKED,
        Images::AllowedOverHttps => HTTPS_IMAGES,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    /// WebKit's reading of the few features the lists use.
    fn verdict(images: Images, url: &str, resource: &str) -> (bool, bool) {
        let rules: Vec<Value> = serde_json::from_str(content_rules(images)).expect("rules parse");
        let (mut blocked, mut cookies) = (false, true);

        for rule in &rules {
            let trigger = &rule["trigger"];
            let filter = trigger["url-filter"].as_str().expect("a filter");
            let matches_url = match filter.strip_prefix('^') {
                Some(prefix) => url.to_ascii_lowercase().starts_with(prefix),
                None => {
                    assert_eq!(filter, ".*", "the test reads only these filters");
                    true
                }
            };
            let matches_type = trigger["resource-type"]
                .as_array()
                .is_none_or(|types| types.iter().any(|t| t == resource));

            if matches_url && matches_type {
                match rule["action"]["type"].as_str().expect("an action") {
                    "block" => blocked = true,
                    "ignore-previous-rules" => (blocked, cookies) = (false, true),
                    "block-cookies" => cookies = false,
                    other => panic!("unexpected action {other}"),
                }
            }
        }

        (!blocked, cookies)
    }

    const TYPES: [&str; 13] = [
        "document",
        "image",
        "style-sheet",
        "script",
        "font",
        "raw",
        "svg-document",
        "media",
        "popup",
        "ping",
        "fetch",
        "websocket",
        "other",
    ];

    const REMOTE: [&str; 7] = [
        "https://tracker.example/x",
        "http://tracker.example/x",
        "http://192.168.1.1/x",
        "ftp://tracker.example/x",
        "file:///etc/hosts",
        "wss://tracker.example/x",
        "blob:https://tracker.example/x",
    ];

    #[test]
    fn a_blocked_message_reaches_nothing_outside_itself() {
        for url in REMOTE {
            for resource in TYPES {
                assert_eq!(
                    verdict(Images::Blocked, url, resource),
                    (false, false),
                    "{resource} {url}"
                );
            }
        }
    }

    #[test]
    fn allowed_images_load_over_https_and_nothing_else_does() {
        for url in REMOTE {
            for resource in TYPES {
                let expected = resource == "image" && url.starts_with("https://");
                assert_eq!(
                    verdict(Images::AllowedOverHttps, url, resource),
                    (expected, false),
                    "{resource} {url}"
                );
            }
        }
    }

    #[test]
    fn images_and_fonts_inside_the_document_are_drawn_either_way() {
        for images in [Images::Blocked, Images::AllowedOverHttps] {
            for resource in TYPES {
                let expected = matches!(resource, "image" | "font");
                assert_eq!(
                    verdict(images, "data:image/png;base64,AA", resource).0,
                    expected,
                    "{resource}"
                );
            }
        }
    }
}
