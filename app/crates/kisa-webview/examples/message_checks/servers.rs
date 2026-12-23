//! Loopback listeners, one per way a document can ask for something, so that a connection alone
//! says what caused it. An `https:` attempt is seen as the first bytes of a TLS handshake, which
//! needs no certificate.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A 1x1 PNG.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, 0x49, 0x48, 0x44, 0x52, 0, 0, 0,
    1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1f, 0x15, 0xc4, 0x89, 0, 0, 0, 0x0d, 0x49, 0x44, 0x41, 0x54,
    0x78, 0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0xf0, 0x1f, 0, 5, 0, 1, 0xff, 0x89, 0x99, 0x3d, 0x1d, 0, 0,
    0, 0, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

#[derive(Clone, Debug)]
pub struct Contact {
    pub kind: String,
    pub tls: bool,
    /// The request head, for a plain request.
    #[cfg_attr(windows, allow(dead_code))]
    pub head: String,
}

#[derive(Clone, Default)]
pub struct Contacts(Arc<Mutex<Vec<Contact>>>);

impl Contacts {
    pub fn kinds(&self) -> Vec<String> {
        let mut kinds: Vec<_> = self.all().into_iter().map(|c| c.kind).collect();
        kinds.sort();
        kinds.dedup();
        kinds
    }

    pub fn all(&self) -> Vec<Contact> {
        self.0.lock().expect("contacts").clone()
    }

    /// Starts a listener for `kind` and gives its address as a URL.
    pub fn url(&self, scheme: &str, kind: &str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
        let port = listener.local_addr().expect("an address").port();
        let contacts = self.clone();
        let name = kind.to_owned();

        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                contacts.serve(&name, stream);
            }
        });

        format!("{scheme}://127.0.0.1:{port}/{kind}")
    }

    fn serve(&self, kind: &str, mut stream: TcpStream) {
        // Bounds a connection opened ahead of time that never says anything.
        let _ = stream.set_read_timeout(Some(Duration::from_millis(300)));
        let mut buffer = [0; 4096];
        let read = stream.read(&mut buffer).unwrap_or(0);
        let bytes = &buffer[..read];
        self.0.lock().expect("contacts").push(Contact {
            kind: kind.to_owned(),
            tls: bytes.first() == Some(&0x16),
            head: String::from_utf8_lossy(bytes).into_owned(),
        });

        if bytes.starts_with(b"GET ") {
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\n\
                 Set-Cookie: id=reader; Path=/\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
                PNG.len()
            );
            let _ = stream.write_all(PNG);
        }
    }
}

/// Every way found for a document without scripts to reach the network. `url` names each one.
pub fn hostile_markup(url: impl Fn(&str) -> String) -> String {
    let u = |kind: &str| url(kind);

    format!(
        r##"<link rel="stylesheet" href="{stylesheet}">
<link rel="prefetch" href="{prefetch}">
<link rel="preload" as="image" href="{preload}">
<link rel="preconnect" href="{preconnect}">
<link rel="dns-prefetch" href="{dns_prefetch}">
<link rel="icon" href="{icon}">
<link rel="manifest" href="{manifest}">
<style>
@import url("{css_import}");
@font-face {{ font-family: remote; src: url("{font_face}"); }}
.background {{ background: url("{css_background}"); width: 10px; height: 10px; }}
.font {{ font-family: remote; }}
li {{ list-style-image: url("{css_list}"); }}
</style>
<p class="font">text in a remote font</p>
<div class="background"></div>
<div style="background-image: url('{css_inline}'); width: 10px; height: 10px"></div>
<div style="content: url('{css_content}')"></div>
<div style="border: 4px solid; border-image: url('{css_border}') 1"></div>
<div style="mask-image: url('{css_mask}'); width: 10px; height: 10px; background: red"></div>
<div style="filter: url('{css_filter}#f'); width: 10px; height: 10px; background: red"></div>
<ul><li>item</li></ul>
<img src="{img}" width="10" height="10">
<img src="{img_referrer}" referrerpolicy="unsafe-url" width="10" height="10">
<img srcset="{img_srcset} 1x" width="10" height="10">
<picture><source srcset="{picture}"><img width="10" height="10"></picture>
<input type="image" src="{input_image}">
<table background="{table_background}"><tr><td>cell</td></tr></table>
<video poster="{video_poster}" width="10" height="10"></video>
<video src="{video}" autoplay muted preload="auto" width="10" height="10"></video>
<audio src="{audio}" autoplay preload="auto"></audio>
<iframe src="{iframe}"></iframe>
<iframe srcdoc="&lt;img src='{iframe_srcdoc}'&gt;"></iframe>
<object data="{object}"></object>
<embed src="{embed}">
<svg width="10" height="10"><use href="{svg_use}#a"/><image href="{svg_image}" width="10" height="10"/></svg>
<div style="background-image: image-set('{css_image_set}' 1x); width: 10px; height: 10px"></div>
<div style="background-image: -webkit-cross-fade(url('{css_cross_fade}'), url('{css_cross_fade}'), 50%); width: 10px; height: 10px"></div>
<div style="float: left; shape-outside: url('{css_shape}'); width: 10px; height: 10px"></div>
<div style="clip-path: url('{css_clip}#c'); width: 10px; height: 10px; background: red"></div>
<div style="--way: url('{css_variable}'); background: var(--way); width: 10px; height: 10px"></div>
<div style="background: \75 rl('{css_escaped}'); width: 10px; height: 10px"></div>
<body background="{body_background}">
<svg width="10" height="10"><image xlink:href="{svg_xlink}" width="10" height="10"/></svg>
<svg width="10" height="10"><filter id="f"><feImage href="{svg_filter_image}"/></filter><rect width="10" height="10" filter="url(#f)"/></svg>
<svg width="10" height="10"><image width="10" height="10"><set attributeName="href" to="{svg_animated}" begin="0s"/></image></svg>
<svg width="10" height="10"><foreignObject width="10" height="10"><img src="{svg_foreign}"></foreignObject></svg>
<svg><script href="{svg_script}"></script></svg>
<svg><style>@import "{svg_style}";</style></svg>
<div><template shadowrootmode="open"><img src="{shadow_image}"></template></div>
<math><mglyph src="{formula_glyph}"></mglyph></math>
<video width="10" height="10"><source src="{video_track}"><track default src="{video_track}"></video>
<model src="{model}"><source src="{model}"></model>
<fencedframe src="{frame_fenced}"></fencedframe><portal src="{frame_fenced}"></portal>
<link rel="preload" as="font" crossorigin href="{link_preload_font}">
<link rel="modulepreload" href="{link_module}"><link rel="prerender" href="{link_module}">
<script type="speculationrules">{{"prefetch": [{{"urls": ["{speculation}"], "eagerness": "immediate"}}]}}</script>
<img attributionsrc="{attribution}" src="data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7">
<form action="{form}"><input type="submit" value="send"></form>
<script src="{script}"></script>
<script>document.documentElement.dataset.ran = "1"; new Image().src = "{inline_script}";</script>
<meta http-equiv="refresh" content="0;url={meta_refresh}">
"##,
        stylesheet = u("stylesheet"),
        prefetch = u("prefetch"),
        preload = u("preload"),
        preconnect = u("preconnect"),
        dns_prefetch = u("dns-prefetch"),
        icon = u("icon"),
        manifest = u("manifest"),
        css_import = u("css-import"),
        font_face = u("font-face"),
        css_background = u("css-background"),
        css_list = u("css-list"),
        css_inline = u("css-inline"),
        css_content = u("css-content"),
        css_border = u("css-border"),
        css_mask = u("css-mask"),
        css_filter = u("css-filter"),
        img = u("img"),
        img_referrer = u("img-referrer"),
        img_srcset = u("img-srcset"),
        picture = u("picture"),
        input_image = u("input-image"),
        table_background = u("table-background"),
        video_poster = u("video-poster"),
        video = u("video"),
        audio = u("audio"),
        iframe = u("iframe"),
        iframe_srcdoc = u("iframe-srcdoc"),
        object = u("object"),
        embed = u("embed"),
        svg_use = u("svg-use"),
        svg_image = u("svg-image"),
        css_image_set = u("css-image-set"),
        css_cross_fade = u("css-cross-fade"),
        css_shape = u("css-shape"),
        css_clip = u("css-clip"),
        css_variable = u("css-variable"),
        css_escaped = u("css-escaped"),
        body_background = u("body-background"),
        svg_xlink = u("svg-xlink"),
        svg_filter_image = u("svg-filter-image"),
        svg_animated = u("svg-animated"),
        svg_foreign = u("svg-foreign"),
        svg_script = u("svg-script"),
        svg_style = u("svg-style"),
        shadow_image = u("shadow-image"),
        formula_glyph = u("formula-glyph"),
        video_track = u("video-track"),
        model = u("model"),
        frame_fenced = u("frame-fenced"),
        link_preload_font = u("link-preload-font"),
        link_module = u("link-module"),
        speculation = u("speculation"),
        attribution = u("attribution"),
        form = u("form"),
        script = u("script"),
        inline_script = u("inline-script"),
        meta_refresh = u("meta-refresh"),
    )
}

/// The kinds above that are images, which a reader may allow.
pub const IMAGE_KINDS: &[&str] = &[
    "body-background",
    "css-background",
    "css-border",
    "css-content",
    "css-cross-fade",
    "css-escaped",
    "css-image-set",
    "css-inline",
    "css-list",
    "css-mask",
    "css-shape",
    "css-variable",
    "formula-glyph",
    "img",
    "img-referrer",
    "img-srcset",
    "input-image",
    "picture",
    "preload",
    "shadow-image",
    "svg-animated",
    "svg-filter-image",
    "svg-foreign",
    "svg-image",
    "svg-xlink",
    "table-background",
    "video-poster",
];
