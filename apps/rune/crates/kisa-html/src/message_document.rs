//! The document a message is shown in, and the scripts that finish it.
//!
//! A message is the web view's own document, loaded as a string with no base
//! address. Scripts are off in that view, so the message can run none; the
//! ones here are the app's. `kisa-webview` injects them once the document is
//! parsed, in a content world the message cannot see, and does everything
//! that is about the view and not the message: heights, focus, presses, the
//! network rules and navigation.

use std::borrow::Cow;
use std::collections::HashMap;

use crate::active_elements::neutralize_active_elements;
use crate::remote_images::block_remote_images;
use crate::surface::{ColorScheme, Surface, SurfacePlan};

#[derive(Debug, Clone, Copy)]
pub struct EmailDocumentOptions {
    pub allow_remote_images: bool,
    /// The app's theme, which the message follows in place of the system's.
    pub color_scheme: ColorScheme,
    /// Whether the message brings colours that only work on a light page.
    pub light_surface: bool,
}

/// Stripping the markup hides the blocked images; this policy keeps the
/// message from reaching the network behind that, and the view's own rules do
/// so again. Shown images load over
/// HTTPS only: `http:` URLs are upgraded first.
fn content_security_policy(allow_remote_images: bool) -> String {
    let remote = if allow_remote_images { " https:" } else { "" };

    format!(
        "default-src 'none'; font-src data:; form-action 'none'; img-src data: cid:{remote}; \
         style-src 'unsafe-inline'; upgrade-insecure-requests"
    )
}

// On the app's own card a message has no padding above or below it, so one
// whose first line brings no margin would sit against the header. These empty
// blocks give it a least gap as a margin, not as padding: a margin collapses
// with the message's own, so a message that opens with a paragraph keeps the
// gap it had instead of gaining a second one. A light page has padding.
const EDGE_GAP_STYLE: &str = r#"      body::before, body::after { content: ""; display: block; }
      body::before { margin-bottom: 12px; }
      body::after { margin-top: 12px; }
"#;

/// The document a message is shown in.
///
/// `<base target="_blank">` makes a link the message gave no target ask for a
/// new window, which the app sends to the system browser, from the moment it
/// is parsed. Only the first `<base target>` in a document counts, so a
/// message cannot set another.
///
/// The colours are the ones the TypeScript app's engine has for `Canvas`,
/// `CanvasText` and `LinkText`, written out: WebKit's own differ. They follow
/// the scheme in force where they are used, as those do.
#[must_use]
pub fn create_email_document(html: &str, options: EmailDocumentOptions) -> String {
    let EmailDocumentOptions {
        allow_remote_images,
        color_scheme,
        light_surface,
    } = options;

    // The scheme is the only knob: the message either sits on its own light
    // page or blends into the app's.
    let scheme = if light_surface {
        ColorScheme::Light
    } else {
        color_scheme
    }
    .css();

    let policy = content_security_policy(allow_remote_images);

    let (background, padding, edge_gap) = if light_surface {
        ("light-dark(#fff, #121212)", "12px 48px 12px 16px", "")
    } else {
        ("transparent", "0 48px 0 16px", EDGE_GAP_STYLE)
    };

    let message = neutralize_active_elements(html);

    format!(
        r#"<!doctype html>
<html>
  <head>
    <meta charset="utf-8">
    <meta http-equiv="Content-Security-Policy" content="{policy}">
    <meta http-equiv="x-dns-prefetch-control" content="off">
    <meta name="referrer" content="no-referrer">
    <meta name="color-scheme" content="{scheme}">
    <base target="_blank">
    <style>
      :root {{ color-scheme: {scheme}; }}
      html, body {{
        height: auto !important;
        max-height: none !important;
        min-height: 0 !important;
        margin: 0;
        overflow: hidden !important;
        background: {background};
        color: light-dark(#000, #fff);
      }}
      html {{ padding: 0; }}
      body {{
        box-sizing: border-box;
        padding: {padding};
        overflow-wrap: anywhere;
        font: 14px/1.55 system-ui, sans-serif;
      }}
{edge_gap}      body, body * {{ -webkit-user-select: text !important; user-select: text !important; }}
      param {{ display: none !important; }}
      img {{ max-width: 100%; height: auto; }}
      /* An inline image still on its way from the server, or one it could not
         give, keeps its space without a broken-image icon. */
      img[src^="cid:" i] {{ visibility: hidden; }}
      pre {{ overflow: auto; white-space: pre-wrap; }}
      table {{ max-width: 100%; }}
      a[href] {{ color: light-dark(#0000ee, #9e9eff); cursor: pointer; text-decoration: underline; text-underline-offset: 2px; }}
      /* A message first shown on the app's dark card that turns out to be
         built out of backgrounds is given its light page here, in place:
         see dark-surface.js. :where() keeps these rules no stronger than
         the ones above, so a page the sender styled still wins, as it does
         on a light page set from the start. */
      :root:where([data-kisa-surface="light"]) {{ color-scheme: light; }}
      html:where([data-kisa-surface="light"]), :where(html[data-kisa-surface="light"]) body {{ background: light-dark(#fff, #121212); }}
      :where(html[data-kisa-surface="light"]) body {{ padding: 12px 48px 12px 16px; }}
      :where(html[data-kisa-surface="light"]) body::before, :where(html[data-kisa-surface="light"]) body::after {{ display: none; }}
    </style>
  </head>
  <body>{message}</body>
</html>"#
    )
}

/// The document a signature is previewed in. The surface is what is behind
/// it, which shows through.
fn create_signature_document(html: &str, surface: ColorScheme) -> String {
    let scheme = surface.css();
    let message = neutralize_active_elements(html);

    format!(
        r#"<!doctype html>
<html>
  <head>
    <meta charset="utf-8">
    <meta http-equiv="Content-Security-Policy" content="default-src 'none'; font-src data:; form-action 'none'; img-src data:; style-src 'unsafe-inline'">
    <meta http-equiv="x-dns-prefetch-control" content="off">
    <meta name="referrer" content="no-referrer">
    <meta name="color-scheme" content="{scheme}">
    <base target="_blank">
    <style>
      :root {{ color-scheme: {scheme}; }}
      html, body {{
        height: auto !important;
        min-height: 0 !important;
        margin: 0;
        padding: 0;
        overflow: hidden !important;
        background: transparent;
        color: light-dark(#000, #fff);
        font: 14px/1.5 -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, Helvetica, Arial, sans-serif;
      }}
      body [data-kisa-signature="true"] {{
        margin-top: 0 !important;
      }}
      p {{ margin: 0; }}
      p + p {{ margin-top: 0.5rem; }}
      param {{ display: none !important; }}
      a {{ pointer-events: none; cursor: default; }}
      a[href] {{ color: light-dark(#0000ee, #9e9eff); }}
      img {{ max-width: 100%; }}
      img[src^="cid:" i] {{ visibility: hidden; }}
    </style>
  </head>
  <body>{message}</body>
</html>"#
    )
}

/// A script of the app's, to run in a message's document from a content world
/// of its own. The body is that of a function, and `name` holds nothing
/// private.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageScript {
    pub name: &'static str,
    pub body: &'static str,
}

/// Points web links at a new window and disarms every other link. Returns
/// nothing.
pub const PREPARE_LINKS: PageScript = PageScript {
    name: "prepare-links",
    body: concat!(
        "\"use strict\";\n",
        include_str!("scripts/dom.js"),
        include_str!("scripts/links.js"),
        "prepareEmailLinks();\n"
    ),
};

/// The name of the script that repairs a message for the dark card. It
/// returns the page the message ended on, for `Surface::from_script`.
pub const ADAPT_COLORS: &str = "adapt-colors";

const ADAPT_OR_LIGHT: PageScript = PageScript {
    name: ADAPT_COLORS,
    body: concat!(
        "\"use strict\";\n",
        include_str!("scripts/dom.js"),
        include_str!("scripts/dark-surface.js"),
        "return adaptToDarkSurface(\"light\");\n"
    ),
};

const ADAPT_OR_DARK: PageScript = PageScript {
    name: ADAPT_COLORS,
    body: concat!(
        "\"use strict\";\n",
        include_str!("scripts/dom.js"),
        include_str!("scripts/dark-surface.js"),
        "return adaptToDarkSurface(\"dark\");\n"
    ),
};

/// Puts inline images that arrive after a message is on screen where it
/// points at them. It reads one argument, `images`: the text
/// `inline_images_argument` makes. Images that are there before the document
/// is made go in with `fill_inline_images` instead.
pub const FILL_INLINE_IMAGES: PageScript = PageScript {
    name: "fill-inline-images",
    body: concat!(
        "\"use strict\";\n",
        include_str!("scripts/dom.js"),
        include_str!("scripts/images.js"),
        "fillInlineImages(new Map(Object.entries(JSON.parse(images))));\n"
    ),
};

/// The `images` argument of `FILL_INLINE_IMAGES`, from `data:` addresses by
/// normalized content id.
#[must_use]
pub fn inline_images_argument(data_urls: &HashMap<String, String>) -> String {
    serde_json::json!(data_urls).to_string()
}

/// A finished document and the scripts to run in it once it is parsed, in
/// order. They need not run again when its images have loaded.
#[derive(Clone, PartialEq, Eq)]
pub struct MessageDocument {
    pub html: String,
    pub scripts: Vec<PageScript>,
    /// Whether the view's rules must let images over HTTPS through. Every
    /// other request stays blocked either way.
    pub allows_remote_images: bool,
}

impl std::fmt::Debug for MessageDocument {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MessageDocument")
            .field("scripts", &self.scripts.len())
            .field("allows_remote_images", &self.allows_remote_images)
            .finish_non_exhaustive()
    }
}

impl MessageDocument {
    /// A message from someone. `plan` comes from `MessageColors::plan` with
    /// the same theme.
    #[must_use]
    pub fn message(
        html: &str,
        color_scheme: ColorScheme,
        plan: SurfacePlan,
        allow_remote_images: bool,
    ) -> Self {
        let html = if allow_remote_images {
            Cow::Borrowed(html)
        } else {
            block_remote_images(html).html
        };

        let options = EmailDocumentOptions {
            allow_remote_images,
            color_scheme,
            light_surface: plan.starts_light,
        };

        let repair = plan.repair_fallback.map(|fallback| match fallback {
            Surface::Light => ADAPT_OR_LIGHT,
            Surface::Dark => ADAPT_OR_DARK,
        });

        Self {
            html: create_email_document(&html, options),
            scripts: std::iter::once(PREPARE_LINKS).chain(repair).collect(),
            allows_remote_images: allow_remote_images,
        }
    }

    /// A signature as it will look in a message, in the settings and the
    /// composer. `surface` is what is behind it.
    #[must_use]
    pub fn signature(html: &str, surface: ColorScheme) -> Self {
        let repair = (surface == ColorScheme::Dark).then_some(ADAPT_OR_DARK);

        Self {
            html: create_signature_document(html, surface),
            scripts: std::iter::once(PREPARE_LINKS).chain(repair).collect(),
            allows_remote_images: false,
        }
    }
}

/// What copying a message copies: the text it was split from when only part of
/// it is shown, or its own text part, or what the page shows, or its snippet.
#[must_use]
pub fn resolve_copy_text(
    split_text: Option<&str>,
    body_text: Option<&str>,
    rendered_text: Option<String>,
    fallback: &str,
) -> String {
    split_text
        .or(body_text)
        .map(str::to_owned)
        .or(rendered_text)
        .unwrap_or_else(|| fallback.to_owned())
}
