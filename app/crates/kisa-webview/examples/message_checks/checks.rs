//! The checks themselves, in the order they run.

use std::path::PathBuf;
use std::time::{Duration, Instant};

#[cfg(not(windows))]
use kisa_webview::content_rules;
use kisa_webview::{Area, Document, Event, Failure, Images, MessageView, Script, ScriptValue};
use rune::AppHandle;

use crate::driver::{Driver, LOG, PADDING, State, TITLE, message, message_view, shown};
use crate::native::{self, Mods, window};
use crate::servers::{Contacts, IMAGE_KINDS, hostile_markup};

/// How long a request that must not come is given to come. What a page without protection does in
/// this time is checked too, so the wait is known to be long enough.
const GRACE: Duration = Duration::from_millis(2500);

pub fn run(handle: AppHandle<State>, plain_rules: PathBuf, pictures: Option<PathBuf>) -> usize {
    let mut driver = Driver::new(handle);
    #[cfg(not(target_os = "macos"))]
    native::focus_window();
    driver.main(|_, _| native::keep_in_front(&window(TITLE)));
    let on_screen = driver.until(|_| native::web_view(&window(TITLE)).is_some());
    let views = driver.main(|state, _| {
        let live = state.view.as_ref().is_some_and(|view| view.is_live());
        format!("live={live} {}", native::describe(&window(TITLE)))
    });
    driver.check("the message view is in the window", on_screen, &views);

    if !on_screen {
        println!("{views}");
        return driver.failed;
    }

    network(&mut driver, plain_rules);
    as_shown(&mut driver);
    #[cfg(target_os = "linux")]
    barrier(&mut driver);
    scripts(&mut driver);
    drawing(&driver, "before the sizes");
    heights(&mut driver);
    drawing(&driver, "after the sizes");
    links(&mut driver);
    keys(&mut driver);
    wheel(&mut driver);
    drawing(&driver, "before the pictures");
    pictures_and_layers(&mut driver, pictures.clone());
    #[cfg(target_os = "macos")]
    menu(&mut driver);
    #[cfg(target_os = "macos")]
    app_kit(&mut driver, pictures);
    drawing(&driver, "after the pictures");
    #[cfg(not(target_os = "macos"))]
    strips(&mut driver, pictures);
    ahead(&mut driver);
    overtaken(&mut driver);
    crash(&mut driver);
    teardown(&mut driver);

    println!("\n{} passed, {} failed", driver.passed, driver.failed);
    driver.failed
}

/// Prints how the message is being drawn. Timers are of no use for that: WebView2 runs none in a page
/// whose scripts are off.
fn drawing(driver: &Driver, when: &str) {
    driver.eval(
        "globalThis.kisaFrames = 0; \
         const count = () => { globalThis.kisaFrames += 1; requestAnimationFrame(count); }; \
         requestAnimationFrame(count); return 1;",
    );
    std::thread::sleep(Duration::from_secs(1));
    let page = driver.eval(
        "return `${globalThis.kisaFrames} frames in a second, ${window.innerWidth} wide, \
         ${document.visibilityState}`;",
    );
    let view = driver.main(|state, _| state.view.as_ref().expect("a view").describe());
    driver.note(format!(
        "{when}: {}; {view}",
        page.as_str().unwrap_or("no answer")
    ));
}

fn network(driver: &mut Driver, plain_rules: PathBuf) {
    // What the same page does with nothing to stop it.
    let control = Contacts::default();
    let html = hostile_markup(|kind| control.url("http", kind));
    // The refresh would end the page before the rest has loaded, so it gets a page of its own.
    let (page, refresh) = html
        .split_once("<meta http-equiv=\"refresh\"")
        .expect("a refresh at the end");
    let pages = [
        format!("<!doctype html>{page}"),
        format!("<!doctype html><meta http-equiv=\"refresh\"{refresh}"),
    ];

    for page in pages {
        let folder = plain_rules.clone();
        driver.main(move |_, _| {
            native::load_unprotected(&window(TITLE), page, None, &folder);
        });
    }

    // Its programs may have to start first, which took WebView2 45 seconds on a new machine.
    let deadline = Instant::now() + Duration::from_secs(120);

    while control.kinds().is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }

    std::thread::sleep(GRACE);
    let reached = control.kinds();
    driver.check(
        "control: an unprotected page does reach the servers",
        // On Linux only the rules are missing there, and WebView2 has its own idea of some.
        reached.len() > 20 && reached.iter().any(|kind| kind == "meta-refresh")
            || !cfg!(target_os = "macos") && reached.len() > 12,
        &reached,
    );
    driver.note(format!("{} ways: {}", reached.len(), reached.join(" ")));
    driver.main(|_, _| native::drop_unprotected());

    for (images, label) in [
        (Images::Blocked, "blocked"),
        (Images::AllowedOverHttps, "allowed"),
    ] {
        for scheme in ["http", "https"] {
            for with_policy in [false, true] {
                let contacts = Contacts::default();
                let markup = hostile_markup(|kind| contacts.url(scheme, kind));
                // Without a policy the rule list and the navigation policy stand alone.
                let document = if with_policy {
                    message(&markup, images)
                } else {
                    Document::new(format!("<!doctype html>{markup}"), images)
                };
                let ready = driver.load(document).is_some();
                std::thread::sleep(GRACE);
                let reached = contacts.kinds();
                let policy = if with_policy { "with" } else { "without" };
                let name = format!("images {label}, {scheme} addresses, {policy} a policy");

                if images == Images::AllowedOverHttps && scheme == "https" {
                    let others: Vec<_> = reached.iter().filter(|kind| !is_image(kind)).collect();
                    driver.check(
                        &format!("{name}: images are asked for, nothing else is"),
                        ready && others.is_empty() && reached.iter().any(|kind| kind == "img"),
                        &reached,
                    );
                    driver.check(
                        &format!("{name}: every request is encrypted"),
                        contacts.all().iter().all(|contact| contact.tls),
                        contacts.all(),
                    );
                    driver.note(reached.join(" "));
                } else {
                    let plain = contacts.all().iter().any(|contact| !contact.tls);
                    // With a policy, WebKit may upgrade a plain address, and the request it then
                    // makes is encrypted.
                    let upgraded = images == Images::AllowedOverHttps && with_policy && !plain;
                    let what = if images == Images::Blocked {
                        "nothing is asked for"
                    } else {
                        "no plain request leaves"
                    };
                    driver.check(
                        &format!("{name}: {what}"),
                        ready && (reached.is_empty() || upgraded),
                        &reached,
                    );

                    if upgraded {
                        driver.note(format!("upgraded: {}", reached.join(" ")));
                    }
                }
            }
        }
    }

    #[cfg(windows)]
    driver.note("not checked: what an allowed image request carries, which has no plain form here");
    #[cfg(not(windows))]
    image_requests(driver, plain_rules);
}

/// Whether a server may be reached this way once the reader allows images.
fn is_image(kind: &str) -> bool {
    // To WebView2 the shape a style cuts out is an image as well. And it connects to a frame's
    // address, though it asks for nothing there. Who may send images learns no more from that.
    IMAGE_KINDS.contains(&kind) || cfg!(windows) && matches!(kind, "css-clip" | "iframe")
}

/// The same as Kisa really shows it: cleaned, with its own policy and its scripts.
fn as_shown(driver: &mut Driver) {
    for allows_images in [false, true] {
        let contacts = Contacts::default();
        let target = contacts.url("https", "link");
        let markup = format!(
            r#"{}<svg><a href="{target}"><set attributeName="href" to="{target}"/><text>a</text></a></svg>
<svg><a xlink:href="{target}"><animate attributeName="xlink:href" values="{target}"/></a></svg>
<math href="{target}"><mtext href="{target}">b</mtext></math>
<a href="javascript:alert(1)">c</a><a href="{target}" ping="{target}" download>d</a>"#,
            hostile_markup(|kind| contacts.url("https", kind)),
        );
        let ready = driver.load(shown(&markup, allows_images)).is_some();
        std::thread::sleep(GRACE);
        let reached = contacts.kinds();
        let is_kept = if allows_images {
            reached.iter().any(|kind| kind == "img") && reached.iter().all(|kind| is_image(kind))
        } else {
            reached.is_empty()
        };
        let label = if allows_images { "allowed" } else { "blocked" };
        driver.check(
            &format!("a hostile message as Kisa shows it, images {label}, is kept in"),
            ready && is_kept,
            &reached,
        );

        let left = driver.eval(
            "return [...document.querySelectorAll(
                'svg a[*|href], svg set[attributeName$=href], svg animate, math[*|href], \
                math [*|href], a[ping], a[download], a[href^=javascript], a[href]:not([target=_blank])'
            )].map((element) => element.outerHTML).join(' ');",
        );
        driver.check(
            &format!("and only its plain web links are left, images {label}"),
            left.as_str() == Some(""),
            &left,
        );
    }
}

/// What holds a page that found a flaw in WebKit itself.
#[cfg(target_os = "linux")]
fn barrier(driver: &mut Driver) {
    let held = driver.main(|state, _| state.view.as_ref().expect("a view").describe());
    driver.check(
        "the program that draws messages cannot reach the reader's files",
        held.contains("Sandbox") || held.contains("Fence"),
        &held,
    );
    driver.note(held);
}

#[cfg(not(windows))]
fn image_requests(driver: &mut Driver, plain_rules: PathBuf) {
    // What an allowed image request carries can only be read without encryption, so the same rules
    // are tried with the scheme changed.
    let contacts = Contacts::default();
    let html = format!(
        r#"<!doctype html><img src="{}" referrerpolicy="unsafe-url">"#,
        contacts.url("http", "img")
    );
    let rules = content_rules(Images::AllowedOverHttps).replace("^https://", "^http://");
    let first = html.clone();
    driver.main(move |_, _| {
        native::load_unprotected(&window(TITLE), first, Some(rules), &plain_rules);
    });
    let count = contacts.clone();
    driver.until(move |_| !count.all().is_empty());
    driver.main(move |_, _| native::reload_unprotected(html));
    let count = contacts.clone();
    driver.until(move |_| count.all().len() > 1);
    let heads: Vec<_> = contacts
        .all()
        .iter()
        .map(|contact| contact.head.to_ascii_lowercase())
        .collect();
    driver.check(
        "an image request carries no cookie, even after one was set",
        heads.len() > 1 && heads.iter().all(|head| !head.contains("\r\ncookie:")),
        &heads,
    );
    driver.check(
        "an image request carries no referrer",
        heads.iter().all(|head| !head.contains("\r\nreferer:")),
        &heads,
    );
    driver.main(|_, _| native::drop_unprotected());
}

fn scripts(driver: &mut Driver) {
    let start = LOG.len();
    let body = r#"<p id="text">untouched</p>
<img name="body"><img name="documentElement"><img name="querySelectorAll">
<img id="inside" src="data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7">
<script>document.getElementById("text").textContent = "page script ran"</script>
<svg onload="document.getElementById('text').textContent = 'page handler ran'"></svg>"#;
    let document = message(body, Images::Blocked)
        .script(Script::new("adds", "return 20 + 22;"))
        .script(Script::new("throws", "throw new Error('private text');"));
    let height = driver.load(document);
    driver.check(
        "a message that shadows document.body is still measured",
        height.is_some_and(|height| height >= 96.0),
        height,
    );
    let text = driver.eval("return document.getElementById('text').textContent;");
    driver.check(
        "the page's own scripts and handlers do not run",
        text.as_str() == Some("untouched"),
        &text,
    );
    let events = LOG.since(start);
    driver.check(
        "a document script runs with page scripts off and default-src 'none'",
        events.contains(&Event::ScriptFinished {
            name: "adds",
            value: ScriptValue::Number(42.0),
        }),
        &events,
    );
    driver.check(
        "a script that throws is named, without its message",
        events.contains(&Event::Failed(Failure::Script("throws"))),
        &events,
    );
    let inside = driver.eval(
        "const image = document.getElementById('inside'); \
         await image.decode().catch(() => {}); return image.naturalWidth;",
    );
    driver.check(
        "an image inside the document is drawn, and scripts can wait",
        inside.as_number() == Some(1.0),
        &inside,
    );
    let hidden = driver.eval(
        "const probe = document.createElement('script'); \
         probe.textContent = 'document.documentElement.dataset.seen = typeof kisaReady'; \
         document.head.append(probe); return document.documentElement.dataset.seen ?? 'no script';",
    );
    driver.check(
        "a script element added later does not run either",
        hidden.as_str() == Some("no script"),
        &hidden,
    );
}

fn heights(driver: &mut Driver) {
    let tall = r#"<div style="height: 1000px; background: #fde68a">tall</div>"#;
    let height = driver.load(message(tall, Images::Blocked));
    driver.check(
        "a 1000 point message is 1001 high",
        height == Some(1001.0),
        height,
    );

    let short = r#"<div style="height: 200px">short</div>"#;
    let height = driver.load(message(short, Images::Blocked));
    driver.check(
        "a shorter message shrinks the view",
        height == Some(201.0),
        height,
    );

    let height = driver.load(message("one line", Images::Blocked));
    driver.check("a line gets the least height", height == Some(96.0), height);

    let placed = r#"<div style="position: absolute; top: 400px; height: 100px">placed</div>text"#;
    let height = driver.load(message(placed, Images::Blocked));
    driver.check(
        "absolutely placed content counts",
        height == Some(501.0),
        height,
    );

    let hidden = r#"<div style="max-height: 0; overflow: hidden"><div style="height: 900px">
        preheader</div></div><div style="height: 300px">shown</div>"#;
    let height = driver.load(message(hidden, Images::Blocked));
    driver.check(
        "hidden content does not count",
        height == Some(301.0),
        height,
    );

    let (send, receive) = std::sync::mpsc::channel();
    let early = driver.main(move |state, _| {
        // Images inside the document arrive after the first measurement.
        let body = r#"<div style="height: 400px">early</div><img id="late" style="display: block"
            src="data:image/svg+xml,<svg xmlns='http://www.w3.org/2000/svg' width='10' height='300'/>">"#;
        let view = MessageView::new(500.0, move |event| {
            let _ = send.send(event);
        });
        view.load(message(body, Images::Blocked));
        state.early = Some(view);
        500.0
    });
    let measured =
        std::iter::from_fn(|| receive.recv_timeout(Duration::from_secs(5)).ok()).find(|event| {
            *event
                == Event::HeightChanged {
                    height: 701.0,
                    width: early,
                }
        });
    driver.check(
        "a message is measured before it is on screen",
        measured.is_some(),
        &measured,
    );
    driver.main(|state, _| state.early = None);

    let start = LOG.len();
    let screen = r#"<style>.full { min-height: 100vh; height: 50vh }</style>
        <div class="full" style="padding: 40px 0">full</div>
        <div style="height: 100vh">screen</div>"#;
    let height = driver.load(message(screen, Images::Blocked));
    std::thread::sleep(Duration::from_millis(700));
    let reports = LOG
        .since(start)
        .iter()
        .filter(|event| matches!(event, Event::HeightChanged { .. }))
        .count();
    driver.check(
        "viewport heights do not grow with the view",
        height == Some(981.0) && reports <= 2,
        (height, reports),
    );

    let words = format!("<p>{}</p>", "many words in a row ".repeat(120));
    let wide = driver.load(message(&words, Images::Blocked)).unwrap_or(0.0);
    let start = LOG.len();
    driver.main(|state, _| state.narrow = true);
    let narrow = LOG.wait(start, |event| match event {
        Event::HeightChanged { height, width } if (*width - 300.0).abs() < 1.0 => Some(*height),
        _ => None,
    });
    driver.check(
        "a narrower view reports the height of the new layout",
        narrow.is_some_and(|narrow| narrow > wide * 1.8),
        (
            wide,
            narrow,
            driver.main(|_, _| native::message_frame(&window(TITLE))),
            LOG.since(start),
        ),
    );
    let start = LOG.len();
    driver.main(|state, _| state.narrow = false);
    let back = LOG.wait(start, |event| match event {
        Event::HeightChanged { height, .. } if *height == wide => Some(()),
        _ => None,
    });
    driver.check(
        "and shrinks again with the old width",
        back.is_some(),
        LOG.since(start),
    );

    driver.load(message(tall, Images::Blocked));
    let start = LOG.len();
    driver.main(|state, _| {
        state.view.as_ref().expect("a view").set_zoom(1.5);
        // Elsewhere the message is drawn by Rune, with its zoom.
        #[cfg(not(target_os = "macos"))]
        {
            state.zoom = 1.5;
        }
    });
    let width = if cfg!(target_os = "macos") {
        440.0
    } else {
        (700.0_f32 / 1.5 - 40.0).floor()
    };
    let zoomed = LOG.wait(start, |event| match event {
        // The view may get its new size a moment before or after its zoom.
        Event::HeightChanged {
            height,
            width: wide,
        } => (*height == 1001.0 && (wide - width).abs() <= 1.0).then_some(()),
        _ => None,
    });
    driver.check(
        "zoom narrows the message and leaves its height in Rune's points",
        zoomed.is_some(),
        LOG.since(start),
    );
    let start = LOG.len();
    driver.main(|state, _| {
        state.view.as_ref().expect("a view").set_zoom(1.0);
        state.zoom = 1.0;
    });
    LOG.wait(start, |event| match event {
        Event::HeightChanged { height, .. } => (*height == 1001.0).then_some(()),
        _ => None,
    });
    driver.settle(start);
}

/// A window point `x`, `y` into the message.
fn inside(driver: &Driver, x: f64, y: f64) -> (f64, f64) {
    let frame = driver.main(|_, _| native::message_frame(&window(TITLE)));
    (frame[0] + x, frame[1] + y)
}

fn click(driver: &Driver, x: f64, y: f64) {
    let (x, y) = inside(driver, x, y);
    driver.main(move |_, _| native::click(&window(TITLE), x, y));
}

fn links(driver: &mut Driver) {
    let contacts = Contacts::default();
    let target = contacts.url("http", "link");
    let (ping, form) = (contacts.url("http", "ping"), contacts.url("http", "form"));
    let common = format!(
        r#"<a href="{target}" ping="{ping}" style="display: block; height: 50px">web</a>
<a href="file:///etc/hosts" style="display: block; height: 50px">file</a>
<a href="mailto:someone@example.com" style="display: block; height: 50px">mail</a>
<a href="{target}" target="_self" download style="display: block; height: 50px">self</a>
<form action="{form}"><input type="submit" value="send" style="display: block; width: 200px; height: 50px"></form>
<svg width="200" height="50" style="display: block"><a href="{target}"><rect width="200" height="50"/></a></svg>"#
    );
    press_each(
        driver,
        &target,
        &common,
        &[
            ("a pressed web link is reported", true),
            ("a link to a file does nothing", false),
            ("a mail link does nothing", false),
            ("a link into its own window is reported too", true),
            ("a form cannot be sent", false),
            ("a link in a drawing is reported", true),
        ],
    );

    let drawing = |inside: &str| {
        format!(
            r#"<svg width="200" height="50" style="display: block">{inside}<rect width="200" height="50"/></a></svg>"#
        )
    };
    let later = |link: &str, to: &str| {
        drawing(&format!(
            r#"{link}<set attributeName="href" to="{to}" begin="0s" fill="freeze"/>"#
        ))
    };
    let linked = format!(r#"<a href="{target}">"#);
    let script = "javascript:document.getElementById('here').textContent='ran'";
    let rare = [
        format!(
            r#"<div style="height: 50px; font-size: 40px; line-height: 50px; overflow: hidden"><math><mtext href="{target}">formula</mtext></math></div>"#
        ),
        later("<a>", &target),
        later(&linked, script),
        format!(
            r##"<img usemap="#map" width="200" height="50" style="display: block" src="data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7"><map name="map"><area shape="rect" coords="0,0,200,50" href="{target}"></map>"##
        ),
        format!(
            r#"<form><button formaction="{form}" formtarget="_blank" style="display: block; width: 200px; height: 50px">send</button></form>"#
        ),
    ];
    press_each(
        driver,
        &target,
        &rare.concat(),
        &[
            ("a link in a formula is reported", true),
            ("a link that a drawing sets later is reported", true),
            ("a script that a drawing sets later does nothing", false),
            ("a link on part of an image is reported", true),
            ("a button cannot send a form elsewhere", false),
        ],
    );

    // An open connection shows only after its server has waited for a request.
    std::thread::sleep(GRACE);
    driver.check(
        "nothing pressed was fetched",
        contacts.kinds().is_empty(),
        contacts.all(),
    );
    let debug = format!("{:?}", LOG.since(0));
    driver.check(
        "debug output of events holds no address",
        !debug.contains("127.0.0.1"),
        "an address was found",
    );
}

/// Presses one after the other what is stacked in `body`, each 50 points high, and expects some to
/// be reported as a link to `target`, and the others not at all.
fn press_each(driver: &mut Driver, target: &str, body: &str, pressed: &[(&str, bool)]) {
    // Without a policy of its own, so that only this crate stands in the way.
    driver.load(Document::new(
        format!(
            "<!doctype html><style>body {{ margin: 0 }}</style>{body}<p id=\"here\">still here</p>"
        ),
        Images::AllowedOverHttps,
    ));

    for (index, (name, expected)) in pressed.iter().enumerate() {
        let start = LOG.len();
        click(driver, 20.0, index as f64 * 50.0 + 25.0);
        // The page answers in order, so once it answers this it has dealt with the click.
        LOG.wait(start, |event| (*event == Event::Pressed).then_some(()));
        std::thread::sleep(Duration::from_millis(150));
        driver.eval("return 1;");
        let events = LOG.since(start);
        let links: Vec<_> = events
            .iter()
            .filter_map(|event| match event {
                Event::LinkActivated(link) => Some(link.as_str()),
                _ => None,
            })
            .collect();
        let expected: &[&str] = if *expected { &[target] } else { &[] };
        driver.check(name, links == expected, &links);
    }

    let here = driver.eval("return document.getElementById('here')?.textContent ?? 'gone';");
    driver.check(
        "and the message is still shown",
        here.as_str() == Some("still here"),
        &here,
    );
}

fn keys(driver: &mut Driver) {
    let body = r##"<p style="height: 40px; margin: 0">Some text to select</p>
<a id="link" href="https://example.com/" style="display: block; height: 40px">link</a>
<input id="field" style="display: block; height: 40px; width: 200px">
<img name="createElement" hidden>"##;
    driver.load(message(body, Images::Blocked));

    driver.main(|state, _| state.view.as_ref().expect("a view").release_focus());
    let start = LOG.len();
    click(driver, 20.0, 12.0);
    let focused = driver.until(|state| state.view.as_ref().is_some_and(|view| view.has_focus()));
    driver.check(
        "a click gives the message the keyboard",
        focused,
        LOG.since(start),
    );
    driver.check(
        "the click and the focus are reported",
        LOG.since(start).contains(&Event::Pressed)
            && LOG.since(start).contains(&Event::FocusChanged(true)),
        LOG.since(start),
    );

    let press = |driver: &Driver, characters: &'static str, code: u16, flags: Mods| {
        driver.main(move |_, _| native::key(&window(TITLE), characters, code, flags));
    };
    let taken = |driver: &Driver| driver.main(|state, _| std::mem::take(&mut state.keys));

    taken(driver);
    let start = LOG.len();
    press(driver, "j", 0x26, Mods::empty());
    driver.until(|state| !state.keys.is_empty());
    let keys = taken(driver);
    driver.check(
        "a plain key reaches Rune's own key handler",
        keys.len() == 1 && keys[0].contains('j'),
        &keys,
    );
    driver.check(
        "and is reported as forwarded",
        LOG.since(start).contains(&Event::KeyForwarded),
        LOG.since(start),
    );
    press(driver, "k", 0x28, Mods::Command);
    driver.until(|state| !state.keys.is_empty());
    let keys = taken(driver);
    driver.check(
        "a Command shortcut reaches it too",
        keys.len() == 1 && keys[0].contains('k'),
        &keys,
    );
    driver.check(
        "the message keeps the keyboard meanwhile",
        driver.main(|state, _| state.view.as_ref().is_some_and(|view| view.has_focus())),
        (),
    );

    let start = LOG.len();
    press(driver, "a", 0x00, Mods::Command);
    let selected = LOG.wait(start, |event| {
        (*event == Event::SelectionChanged(true)).then_some(())
    });
    driver.check(
        "Command A selects in the message",
        selected.is_some() && taken(driver).is_empty(),
        LOG.since(start),
    );
    // Elsewhere the display is this example's own, and so is its clipboard.
    #[cfg(target_os = "macos")]
    {
        let diverted = driver.main(|_, _| {
            native::divert_pasteboards();
            native::is_diverted()
        });
        assert!(diverted, "the user's clipboard must not be written to");
    }
    press(driver, "c", 0x08, Mods::Command);
    let copied = driver
        .until(|_| native::copied_text().is_some_and(|text| text.contains("Some text to select")));
    driver.check(
        "Command C copies the selection",
        copied && LOG.since(start).contains(&Event::Copied) && taken(driver).is_empty(),
        (driver.main(|_, _| native::copied_text()), LOG.since(start)),
    );

    press(driver, "\t", 0x30, Mods::empty());
    #[cfg(not(target_os = "macos"))]
    std::thread::sleep(Duration::from_millis(200));
    let active = driver.eval("return document.activeElement?.id ?? '';");
    driver.check(
        "Tab moves to the link in the message",
        active.as_str() == Some("link") && taken(driver).is_empty(),
        &active,
    );
    press(driver, "e", 0x0e, Mods::empty());
    driver.until(|state| !state.keys.is_empty());
    let keys = taken(driver);
    driver.check("shortcuts still work on a link", keys.len() == 1, &keys);
    let start = LOG.len();
    press(driver, "\r", 0x24, Mods::empty());
    let opened = LOG.wait(start, |event| {
        matches!(event, Event::LinkActivated(_)).then_some(())
    });
    driver.check(
        "Return opens the focused link",
        opened.is_some() && taken(driver).is_empty(),
        LOG.since(start),
    );

    click(driver, 20.0, 100.0);
    eventually(|| {
        driver
            .eval("return document.activeElement?.id ?? '';")
            .as_str()
            == Some("field")
    });
    press(driver, "x", 0x07, Mods::empty());
    let typed = || driver.eval("return document.getElementById('field').value;");
    // Only a Mac's field is typed into.
    if cfg!(target_os = "macos") {
        eventually(|| typed().as_str() != Some(""));
    } else {
        std::thread::sleep(Duration::from_millis(500));
    }
    let value = typed();
    let keys = taken(driver);
    driver.check(
        "a field in the message keeps its keys",
        // Kisa removes fields from messages. Elsewhere one is not typed into, but no key of it may
        // start a command of Kisa's either.
        (value.as_str() == Some("x") || !cfg!(target_os = "macos")) && keys.is_empty(),
        (&value, &keys),
    );

    let start = LOG.len();
    driver.main(|state, _| state.view.as_ref().expect("a view").release_focus());
    driver.check(
        "the keyboard goes back to Rune",
        LOG.since(start).contains(&Event::FocusChanged(false))
            && !driver.main(|state, _| state.view.as_ref().is_some_and(|view| view.has_focus())),
        LOG.since(start),
    );
    press(driver, "n", 0x2d, Mods::empty());
    driver.until(|state| !state.keys.is_empty());
    let keys = taken(driver);
    driver.check("which hears the next key itself", keys.len() == 1, &keys);
}

/// Whether a press there gets to the message.
#[cfg(not(target_os = "macos"))]
fn reaches(driver: &Driver, x: f64, y: f64) -> bool {
    let start = LOG.len();
    driver.main(move |_, _| native::click(&window(TITLE), x, y));
    std::thread::sleep(Duration::from_millis(300));
    LOG.since(start).contains(&Event::Pressed)
}

#[cfg(target_os = "macos")]
fn reaches(driver: &Driver, x: f64, y: f64) -> bool {
    driver.main(move |_, _| native::is_message_under(&window(TITLE), x, y))
}

/// What the wheel does, notch by notch.
#[cfg(not(target_os = "macos"))]
fn wheel(driver: &mut Driver) {
    let body = r#"<div style="height: 300px; background: #bfdbfe">plain</div>
<div id="wide" style="width: 1600px; height: 200px; background: #fca5a5">wide</div>
<div id="box" style="height: 200px; width: 400px; overflow-y: auto; background: #ddd6fe"><div style="height: 2900px">inner</div></div>
<div style="height: 300px; background: #fed7aa">end</div>"#;
    let turn = |driver: &Driver, x: f64, y: f64, dx: f64, dy: f64| {
        native::hover(x + 3.0, y);
        std::thread::sleep(Duration::from_millis(150));
        native::wheel(x, y, dx, dy);
        std::thread::sleep(Duration::from_millis(150));
        rested_top(driver)
    };
    driver.load(message(body, Images::Blocked));
    let before = rested_top(driver);
    let after = turn(driver, 200.0, 200.0, 0.0, -1.0);
    driver.check(
        "a wheel over a wide message scrolls Rune's list",
        before - after > 100.0,
        (before, after),
    );
    let side = driver.eval("return document.body.scrollLeft;");
    driver.check(
        "and leaves the message where it was",
        side.as_number() == Some(0.0),
        &side,
    );
    let sideways = turn(driver, 200.0, 200.0, -1.0, 0.0);
    let side = driver.eval("return document.body.scrollLeft;");
    driver.check(
        "a sideways wheel scrolls the wide message, and not the list",
        side.as_number().is_some_and(|side| side > 100.0) && (sideways - after).abs() < 0.5,
        (&side, after, sideways),
    );
    let back = turn(driver, 200.0, 200.0, 0.0, 1.0);
    driver.check(
        "a wheel back scrolls the list up",
        back > after,
        (after, back),
    );

    let before = turn(driver, 550.0, 250.0, 0.0, -1.0);
    let (x, y) = inside(driver, 100.0, 600.0);
    // Back from the side, or the box is not there.
    driver.eval("document.body.scrollLeft = 0; return 1;");
    let after = turn(driver, x, y, 0.0, -1.0);
    let inner = driver.eval("return document.getElementById('box').scrollTop;");
    driver.check(
        "a scrolling box inside the message takes its own wheel",
        inner.as_number().is_some_and(|inner| inner > 50.0) && (after - before).abs() < 0.5,
        (&inner, before, after),
    );
    turn(driver, 550.0, 250.0, 0.0, 1.0);
    turn(driver, 550.0, 250.0, 0.0, 1.0);
    driver.load(message("<p>short</p>", Images::Blocked));
}

/// How far down a message the checks go. On Windows a page is scrolled within itself past 12,000
/// pixels.
#[cfg(not(target_os = "macos"))]
const FAR: u32 = if cfg!(windows) { 20_000 } else { 5000 };

/// What only a message drawn in parts can get wrong.
#[cfg(not(target_os = "macos"))]
fn strips(driver: &mut Driver, folder: Option<PathBuf>) {
    #[cfg(target_os = "linux")]
    driver.note(format!(
        "WebKit's pages are {}locked in",
        if native::is_confined() { "" } else { "NOT " }
    ));

    // Every ten points another colour, which says where it is.
    let rows: String = (0..1200)
        .map(|row| {
            format!(
                r#"<div style="height: 10px; background: rgb({}, {}, 77)">{row}</div>"#,
                row % 256,
                row / 256 * 40
            )
        })
        .collect();
    driver.load(message(&rows, Images::Blocked));

    let is_right = |driver: &Driver| {
        let mut last = None;

        for _ in 0..100 {
            let picture = picture(driver, Area::Visible);
            let wrong = picture.as_ref().map(|picture| {
                let [width, height] = picture.size();
                let (_, _, rgba) = picture.pixels().to_rgba().expect("a picture's pixels");
                let from = picture.rect()[1];
                (0..height)
                    .step_by(7)
                    .filter(|line| {
                        let at = ((line * width + width - 5) * 4) as usize;
                        let row = ((from + *line as f32 + 0.5) / 10.0) as u32;
                        let wanted = [(row % 256) as u8, (row / 256 * 40) as u8, 77, 255];
                        // The last point below the rows is empty.
                        row < 1200 && rgba[at..at + 4] != wanted
                    })
                    .count()
            });
            last = Some((picture.map(|picture| picture.rect()), wrong));

            if wrong == Some(0) {
                return Ok(());
            }

            std::thread::sleep(Duration::from_millis(30));
        }

        Err(last)
    };
    let first = is_right(driver);
    driver.check(
        "a long message is drawn where it begins",
        first.is_ok(),
        first,
    );

    let mut wrong = Vec::new();
    for _ in 0..24 {
        native::wheel(350.0, 300.0, 0.0, -1.0);
        std::thread::sleep(Duration::from_millis(60));
        wrong.extend(is_right(driver).err().map(|found| (top(driver), found)));
    }
    driver.check(
        "and everywhere down to its end",
        wrong.is_empty() && top(driver) < -5000.0,
        (top(driver), &wrong),
    );

    if let Some(folder) = &folder {
        native::capture(&window(TITLE), &folder.join("strips.png"));
    }

    let start = LOG.len();
    let link = format!(
        r#"<div style="height: {FAR}px"></div>
        <a href="https://example.com/" style="display: block; height: 3000px">link</a>"#
    );
    driver.load(message(&link, Images::Blocked));
    let far = f64::from(FAR) + 2000.0;
    // The list still stands below it.
    for _ in 0..120 {
        let y = rested_top(driver) + far;

        if (0.0..500.0).contains(&y) {
            break;
        }

        native::wheel(350.0, 300.0, 0.0, if y < 0.0 { 1.0 } else { -1.0 });
    }

    let (x, y) = inside(driver, 100.0, far);
    native::click(&window(TITLE), x, y);
    let pressed = LOG.wait(start, |event| {
        matches!(event, Event::LinkActivated(_)).then_some(())
    });
    driver.check(
        "a press far down lands on what is there",
        pressed.is_some(),
        (x, y),
    );

    let start = LOG.len();
    let words = format!(
        r#"<div style="height: {}px"></div><p style="margin: 0">words to take along</p>"#,
        FAR + 1990
    );
    driver.load(message(&words, Images::Blocked));
    rested_top(driver);
    let (left, line) = inside(driver, 0.0, far);
    native::drag((left + 1.0, line), (left + 300.0, line));
    let selected = LOG.wait(start, |event| {
        (*event == Event::SelectionChanged(true)).then_some(())
    });
    let taken = driver.eval("return window.getSelection().toString();");
    driver.check(
        "words are selected by dragging over them",
        selected.is_some() && taken.as_str() == Some("words to take along"),
        &taken,
    );

    driver.load(message("<p>short</p>", Images::Blocked));

    for _ in 0..20 {
        native::wheel(350.0, 300.0, 0.0, 1.0);
    }

    rested_top(driver);

    for scale in [1.25_f32, 1.5, 0.8] {
        driver.main(move |state, _| {
            state.view.as_ref().expect("a view").set_zoom(scale);
            state.zoom = scale;
        });
        driver.load(message(
            r#"<div style="height: 700px; background: rgb(9, 99, 199)"></div>"#,
            Images::Blocked,
        ));
        let is_filled = (0..100).any(|_| {
            std::thread::sleep(Duration::from_millis(30));
            picture(driver, Area::Rect([0.0, 0.0, 200.0, 690.0])).is_some_and(|picture| {
                let (_, _, rgba) = picture.pixels().to_rgba().expect("a picture's pixels");
                rgba.as_chunks::<4>()
                    .0
                    .iter()
                    .all(|pixel| *pixel == [9, 99, 199, 255])
            })
        });
        driver.check(
            &format!("a message at a scale of {scale} has no seams"),
            is_filled,
            (),
        );
    }

    driver.main(|state, _| {
        state.view.as_ref().expect("a view").set_zoom(1.0);
        state.zoom = 1.0;
    });
}

fn picture(driver: &Driver, area: Area) -> Option<kisa_webview::Snapshot> {
    let (send, receive) = std::sync::mpsc::channel();
    driver.main(move |state, _| {
        state
            .view
            .as_ref()
            .expect("a view")
            .snapshot(area, move |picture| {
                let _ = send.send(picture);
            });
    });
    receive.recv_timeout(Duration::from_secs(10)).ok().flatten()
}

#[cfg(target_os = "macos")]
fn swipe(driver: &Driver, x: f64, y: f64, dx: f64, dy: f64) {
    for step in native::swipe(dx, dy, 6) {
        driver.main(move |_, _| native::wheel(&window(TITLE), x, y, step));
        // One step a frame, as a trackpad sends them.
        std::thread::sleep(Duration::from_millis(12));
    }
}

fn top(driver: &Driver) -> f64 {
    driver.main(|_, _| native::message_frame(&window(TITLE))[1])
}

/// Where the list has come to rest.
fn rested_top(driver: &Driver) -> f64 {
    let mut last = top(driver);

    for _ in 0..200 {
        std::thread::sleep(Duration::from_millis(30));
        let now = top(driver);

        if (now - last).abs() < 0.01 {
            return now;
        }

        last = now;
    }

    last
}

#[cfg(target_os = "macos")]
fn wheel(driver: &mut Driver) {
    let body = r#"<div style="height: 300px; background: #bfdbfe">plain</div>
<div id="wide" style="width: 1600px; height: 200px; background: linear-gradient(90deg, #fca5a5, #86efac)">wide</div>
<div id="box" style="height: 200px; width: 400px; overflow-y: auto; background: #ddd6fe"><div style="height: 900px">inner</div></div>
<div style="height: 300px; background: #fed7aa">end</div>"#;
    driver.load(message(body, Images::Blocked));
    let (x, y) = inside(driver, 200.0, 150.0);
    driver.check(
        "the pointer over the message hits the web view",
        driver.main(move |_, _| native::is_message_under(&window(TITLE), x, y)),
        (),
    );

    let before = rested_top(driver);
    swipe(driver, x, y, 0.0, -20.0);
    let after = rested_top(driver);
    driver.check(
        "a vertical swipe over a wide message scrolls Rune's list",
        before - after > 100.0,
        (before, after),
    );
    let side = driver.eval("return document.body.scrollLeft;");
    driver.check(
        "and leaves the message where it was",
        side.as_number() == Some(0.0),
        &side,
    );

    let before = after;
    swipe(driver, x, y, -30.0, -4.0);
    let after = rested_top(driver);
    let sideways = || driver.eval("return document.body.scrollLeft;");
    eventually(|| sideways().as_number().is_some_and(|side| side > 100.0));
    let side = sideways();
    driver.check(
        "a sideways swipe scrolls the wide message",
        side.as_number().is_some_and(|side| side > 100.0),
        &side,
    );
    driver.check(
        "without moving the list, momentum included",
        (before - after).abs() < 0.5,
        (before, after),
    );

    swipe(driver, x, y, 0.0, 30.0);
    driver.check(
        "a swipe back scrolls the list up",
        rested_top(driver) > after,
        (),
    );

    // Beside the box, until it is on screen.
    let (beside, _) = inside(driver, 500.0, 0.0);
    swipe(driver, beside, y, 0.0, -30.0);
    rested_top(driver);
    let (x, y) = inside(driver, 100.0, 600.0);
    // The first gesture only tells the message where the pointer is.
    driver.main(move |_, _| {
        native::wheel(
            &window(TITLE),
            x,
            y,
            native::Wheel {
                dx: 0.0,
                dy: 0.0,
                phase: native::ENDED,
                momentum: 0,
            },
        );
    });
    driver.eval("return 1;");
    let before = rested_top(driver);
    swipe(driver, x, y, 0.0, -20.0);
    let inner = driver.eval("return document.getElementById('box').scrollTop;");
    driver.check(
        "a scrolling box inside the message takes its own swipes",
        inner.as_number().is_some_and(|inner| inner > 50.0)
            && (rested_top(driver) - before).abs() < 0.5,
        (&inner, before, top(driver)),
    );

    let height = driver.load(message("<p>short</p>", Images::Blocked));
    swipe(driver, beside, 300.0, 0.0, 200.0);
    let before = rested_top(driver);
    let (x, y) = inside(driver, 100.0, 40.0);
    swipe(driver, x, y, -30.0, -8.0);
    driver.check(
        "a message with nothing to scroll sends every swipe on",
        rested_top(driver) < before,
        (height, before),
    );
    swipe(driver, beside, 300.0, 0.0, 200.0);
    rested_top(driver);
}

/// Until a message has drawn itself, the colour behind it is in its place. Windows keeps an older
/// picture of the window under Rune's, which must not be seen there.
#[cfg(windows)]
fn reopened(driver: &mut Driver, body: &str) {
    const OLD: [u8; 3] = [255, 0, 255];
    const BEHIND: [u8; 3] = [0, 128, 64];
    let (x, y) = inside(driver, 300.0, 50.0);
    let height = driver.main(|state, _| {
        state.view = None;
        state.height
    });
    std::thread::sleep(Duration::from_millis(300));
    driver.main(|_, _| native::leave_old_picture(OLD));

    let mut seen: Vec<[u8; 3]> = Vec::new();
    let document = message(body, Images::Blocked);
    let start = LOG.len();
    driver.main(move |state, _| {
        let view = crate::driver::message_view();
        view.set_backdrop(rune::Color::srgb_u8(BEHIND[0], BEHIND[1], BEHIND[2]));
        view.load(document);
        state.view = Some(view);
        state.height = height;
    });
    let is_red = |[red, green, blue]: [u8; 3]| red > 200 && green < 60 && blue < 60;
    let begun = Instant::now();

    // It ends as soon as the message is there, which on a busy machine takes a while.
    while begun.elapsed() < Duration::from_secs(20) {
        let colour = native::colour(x, y);

        if seen.last() != Some(&colour) {
            seen.push(colour);
        }
        if is_red(colour) && begun.elapsed() > Duration::from_millis(1500) {
            break;
        }
    }

    driver.check(
        "a message that opens again shows nothing of what was there before",
        !seen.contains(&OLD),
        &seen,
    );
    driver.check(
        "it has the colour behind it until it is drawn",
        seen.contains(&BEHIND),
        &seen,
    );
    driver.check(
        "and is seen once it is",
        seen.last().is_some_and(|colour| is_red(*colour)),
        &seen,
    );
    LOG.wait(start, |event| (*event == Event::Ready).then_some(()));
    driver.settle(start);
    driver.main(|state, _| {
        let view = state.view.as_ref().expect("a view");
        view.set_backdrop(rune::Color::WHITE);
    });
}

/// What covers a message goes when this is reported, so it must not come before the message is there.
fn drawn(driver: &mut Driver, body: &str) {
    let drawings = |start| {
        let events = LOG.since(start);
        events.iter().filter(|it| **it == Event::Drawn).count()
    };
    driver.main(|state, _| state.height = kisa_webview::MIN_HEIGHT);
    let start = LOG.len();
    let document = message(body, Images::Blocked);
    driver.main(move |state, _| state.view.as_ref().expect("a view").load(document));
    LOG.wait(start, |event| (*event == Event::Ready).then_some(()));
    std::thread::sleep(Duration::from_millis(300));
    driver.check(
        "a message without its height does not count as drawn",
        drawings(start) == 0,
        LOG.since(start),
    );

    driver.settle(start);
    let is_drawn = LOG.wait(start, |event| (*event == Event::Drawn).then_some(()));
    #[cfg(windows)]
    {
        let (x, y) = inside(driver, 300.0, 50.0);
        let [red, green, blue] = driver.main(move |_, _| native::colour(x, y));
        driver.check(
            "a message that says it is drawn is on the screen",
            red > 200 && green < 60 && blue < 60,
            [red, green, blue],
        );
    }
    std::thread::sleep(Duration::from_millis(300));
    driver.check(
        "a message says once that it is drawn",
        is_drawn.is_some() && drawings(start) == 1,
        LOG.since(start),
    );
}

fn pictures_and_layers(driver: &mut Driver, folder: Option<PathBuf>) {
    let body = r#"<div style="height: 100px; background: rgb(255, 0, 0)"></div>
<div style="height: 100px"></div><div style="height: 1000px; background: rgb(0, 0, 255)"></div>"#;
    drawn(driver, body);
    let save = |driver: &Driver, name: &'static str| {
        if let Some(folder) = &folder {
            let file = folder.join(name);
            // Give the window server the frame that was just drawn.
            std::thread::sleep(Duration::from_millis(400));
            driver.main(move |_, _| native::capture(&window(TITLE), &file));
        }
    };
    save(driver, "message.png");

    // Everything else here can be so of a message that nobody sees.
    #[cfg(windows)]
    {
        let (x, y) = inside(driver, 300.0, 50.0);
        let is_red = |[red, green, blue]: [u8; 3]| red > 200 && green < 60 && blue < 60;
        eventually(|| is_red(driver.main(move |_, _| native::colour(x, y))));
        let colour = driver.main(move |_, _| native::colour(x, y));
        driver.check("the message is on the screen", is_red(colour), colour);
    }

    #[cfg(windows)]
    reopened(driver, body);

    // There a picture is what has been drawn so far.
    #[cfg(not(target_os = "macos"))]
    std::thread::sleep(Duration::from_millis(500));
    let whole = picture(driver, Area::Rect([0.0, 0.0, 400.0, 200.0]));
    let size = whole
        .as_ref()
        .map(|picture| (picture.rect(), picture.size()));
    let colours = whole.as_ref().and_then(|picture| {
        let [width, height] = picture.size();
        let (_, _, rgba) = picture.pixels().to_rgba()?;
        let at = |row: u32| {
            let start = ((row * width + width / 2) * 4) as usize;
            [
                rgba[start],
                rgba[start + 1],
                rgba[start + 2],
                rgba[start + 3],
            ]
        };
        Some((at(height / 4), at(height * 3 / 4)))
    });
    driver.check(
        "a picture shows the message, and is clear where the message is",
        colours.is_some_and(|(red, clear)| {
            // WebView2 has the colour behind a message in the page itself.
            let is_clear = if cfg!(windows) {
                clear == [255; 4]
            } else {
                clear[3] == 0
            };
            red[0] > 230 && red[1] < 60 && red[2] < 60 && red[3] == 255 && is_clear
        }),
        (size, colours),
    );
    let visible = picture(driver, Area::Visible);
    driver.check(
        "a picture of the visible part is no taller than the window",
        visible
            .as_ref()
            .is_some_and(|picture| picture.rect()[3] < 520.0 && picture.rect()[3] > 200.0),
        &visible,
    );
    driver.main(move |state, _| state.picture = visible);
    save(driver, "picture-in-place.png");
    driver.main(|state, _| state.picture = None);
    let back = driver.until(|_| native::web_view(&window(TITLE)).is_some());
    driver.check("the message comes back after its picture", back, ());

    driver.main(|state, _| state.popover = true);
    save(driver, "popover.png");
    let (x, y) = (220.0, 100.0);
    driver.check(
        "a popover over the message takes the pointer there",
        eventually(|| !reaches(driver, x, y)),
        (),
    );
    driver.main(|state, _| {
        state.popover = false;
        state.modal = true;
    });
    save(driver, "modal.png");
    let (x, y) = (f64::from(PADDING) + 20.0, 100.0);
    driver.check(
        "a dialog leaves the message visible but out of reach",
        eventually(|| !reaches(driver, x, y)),
        (),
    );
    driver.main(|state, _| state.modal = false);
    driver.check(
        "and gives it back",
        eventually(|| reaches(driver, x, y)),
        (),
    );

    let scheme = r#"<style>:root { color-scheme: light dark }
        @media (prefers-color-scheme: dark) { p { color: rgb(1, 2, 3) } }</style><p>text</p>"#;

    for (appearance, dark) in [
        (kisa_webview::Appearance::Dark, true),
        (kisa_webview::Appearance::Light, false),
    ] {
        driver.main(move |state, _| {
            state
                .view
                .as_ref()
                .expect("a view")
                .set_appearance(appearance);
        });
        driver.load(message(scheme, Images::Blocked));
        let found = driver.eval("return matchMedia('(prefers-color-scheme: dark)').matches;");
        driver.check(
            &format!("the page follows a {appearance:?} appearance"),
            found.as_bool() == Some(dark),
            &found,
        );
    }
}

fn eventually(mut is_so: impl FnMut() -> bool) -> bool {
    (0..50).any(|_| {
        is_so() || {
            std::thread::sleep(Duration::from_millis(50));
            false
        }
    })
}

#[cfg(target_os = "macos")]
fn menu(driver: &mut Driver) {
    let selected = driver.main(|_, _| native::context_menu(&window(TITLE), true));
    driver.check(
        "the menu on selected text is Copy and Select All",
        selected == ["WKMenuItemIdentifierCopy", "", "Select All"],
        &selected,
    );
    let plain = driver.main(|_, _| native::context_menu(&window(TITLE), false));
    driver.check("there is no menu elsewhere", plain.is_empty(), &plain);
}

#[cfg(target_os = "macos")]
fn app_kit(driver: &mut Driver, folder: Option<PathBuf>) {
    use kisa_webview::appkit::dock::{DockProgress, set_dock_progress};

    let file = folder
        .clone()
        .unwrap_or_else(std::env::temp_dir)
        .join("kisa-dock.png");
    let keep = folder.is_some();
    let shown = driver.main(move |_, _| {
        set_dock_progress(DockProgress::Fraction(0.4));
        let shown = native::capture_dock_tile(&file);

        if !keep {
            let _ = std::fs::remove_file(&file);
        }

        shown
    });
    driver.check("the Dock tile shows progress", shown, ());
    let hidden = driver.main(|_, _| {
        set_dock_progress(DockProgress::Hidden);
        !native::has_dock_content()
    });
    driver.check("and goes back to the plain icon", hidden, ());

    sheet(driver, folder);
}

#[cfg(target_os = "macos")]
fn sheet(driver: &mut Driver, folder: Option<PathBuf>) {
    use kisa_webview::appkit::sheet::{end_sheet, present_sheet};
    use rune::{Color, SharedWindowSpec, col, text};

    const SHEET: &str = "Kisa sheet";

    driver.main(|state, tx| {
        let spec = SharedWindowSpec::new("sheet", SHEET, (380.0, 220.0), |_: &State, _| {
            col()
                .w_full()
                .h_full()
                .padding(24.0)
                .fill(Color::srgb_u8(255, 255, 255))
                .child(text("A sheet").color(Color::srgb_u8(20, 20, 22)))
        });
        state.sheet = Some(tx.open_shared_window(spec));
    });
    driver.until(|_| native::has_window(SHEET));
    let presented = driver.main(|state, _| {
        let sheet = state.sheet.as_ref().expect("a sheet window");
        let parent = state.window.as_ref().expect("the example's window");
        parent.with_raw_handle(|parent| {
            sheet.with_raw_handle(|sheet| present_sheet(parent, sheet, 100.0))
        })
    });
    std::thread::sleep(Duration::from_millis(600));
    let offset = driver.main(|_, _| native::sheet_offset(TITLE));
    driver.check(
        "a window slides out of another as its sheet, 100 points down",
        presented == Ok(Ok(Ok(()))) && offset.is_some_and(|offset| (offset - 100.0).abs() < 1.0),
        (&presented, offset),
    );

    if let Some(folder) = folder {
        let file = folder.join("sheet.png");
        driver.main(move |_, _| native::capture(&window(SHEET), &file));
    }

    let ended = driver.main(|state, _| {
        let sheet = state.sheet.as_ref().expect("a sheet window");
        sheet.with_raw_handle(end_sheet)
    });
    let gone = driver.until(|_| native::sheet_offset(TITLE).is_none());
    driver.main(|state, _| {
        if let Some(sheet) = state.sheet.take() {
            sheet.close();
        }
    });
    driver.check("and leaves again", ended == Ok(Ok(())) && gone, &ended);
}

/// The message of a conversation that is likely to be opened is made before that, and only then comes
/// to the window.
fn ahead(driver: &mut Driver) {
    let start = LOG.len();
    let body = r#"<div style="height: 400px; background: rgb(255, 0, 0)">ahead</div>"#;
    let document = message(body, Images::Blocked);
    driver.main(move |state, _| {
        let view = message_view();
        view.load(document);
        state.early = Some(view);
    });
    let is_ready = LOG.wait(start, |event| (*event == Event::Ready).then_some(()));
    // The message still in the window may report a height of its own first.
    let height = LOG.since(start).iter().rev().find_map(|event| match event {
        Event::HeightChanged { height, .. } => Some(*height),
        _ => None,
    });
    driver.check(
        "a message is ready before it is on screen",
        is_ready.is_some() && height == Some(401.0),
        LOG.since(start),
    );

    driver.main(move |state, _| {
        state.view = state.early.take();
        state.height = 401.0;
    });
    let is_drawn = LOG.wait(start, |event| (*event == Event::Drawn).then_some(()));
    driver.check(
        "a message that was ready is drawn once it is on screen",
        is_drawn.is_some(),
        LOG.since(start),
    );
    #[cfg(windows)]
    {
        let (x, y) = inside(driver, 300.0, 50.0);
        let is_red = |[red, green, blue]: [u8; 3]| red > 200 && green < 60 && blue < 60;
        eventually(|| is_red(driver.main(move |_, _| native::colour(x, y))));
        let colour = driver.main(move |_, _| native::colour(x, y));
        driver.check(
            "a message that was ready is to be seen",
            is_red(colour),
            colour,
        );
    }
}

/// A load that is overtaken before WebKit has asked about it, as when the colours of a message
/// change while it is still coming.
fn overtaken(driver: &mut Driver) {
    let start = LOG.len();
    driver.main(|state, _| {
        let view = state.view.as_ref().expect("a view");
        for number in 1..=8 {
            let text = format!(r#"<p id="text">load {number}</p>"#);
            view.load(message(&text, Images::Blocked));
        }
    });
    let ready = LOG.wait(start, |event| (*event == Event::Ready).then_some(()));
    let is_last = || {
        let text = driver.eval("return document.getElementById('text')?.textContent ?? '';");
        text.as_str() == Some("load 8")
    };
    let mut shown = is_last();
    for _ in 0..20 {
        if shown {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
        shown = is_last();
    }
    driver.check(
        "of loads that overtake each other the last is shown",
        ready.is_some() && shown,
        LOG.since(start),
    );
}

fn crash(driver: &mut Driver) {
    driver.load(message(r#"<p id="text">after</p>"#, Images::Blocked));
    let start = LOG.len();

    if !driver.main(|_, _| native::end_web_process(&window(TITLE))) {
        driver.note("skipped: this WebKit cannot end its process on request");
        return;
    }

    let again = LOG.wait(start, |event| (*event == Event::Ready).then_some(()));
    let text = driver.eval("return document.getElementById('text')?.textContent ?? '';");
    driver.check(
        "a message is loaded again after WebKit's process ended",
        again.is_some() && text.as_str() == Some("after"),
        (LOG.since(start), &text),
    );
    let start = LOG.len();
    driver.main(|_, _| native::end_web_process(&window(TITLE)));
    let failed = LOG.wait(start, |event| {
        (*event == Event::Failed(Failure::Crashed)).then_some(())
    });
    driver.check("but not without end", failed.is_some(), LOG.since(start));

    #[cfg(not(target_os = "macos"))]
    {
        driver.load(message(r#"<p id="text">again</p>"#, Images::Blocked));
        let start = LOG.len();
        native::end_programs();
        let again = LOG.wait(start, |event| (*event == Event::Ready).then_some(()));
        let text = driver.eval("return document.getElementById('text')?.textContent ?? '';");
        driver.check(
            "a message is loaded again after the program that draws it ended",
            again.is_some() && text.as_str() == Some("again"),
            (LOG.since(start), &text),
        );
    }
}

fn teardown(driver: &mut Driver) {
    driver.load(message("<p>last</p>", Images::Blocked));
    driver.main(|_, _| native::watch(&window(TITLE)));
    let start = driver.main(|state, _| {
        let view = state.view.take().expect("a view");
        // Counted here, where events arrive: the last message may have said that it is drawn only
        // just now.
        let start = LOG.len();
        // The load is overtaken by the end of the view.
        view.load(message("<p>never shown</p>", Images::Blocked));
        start
    });
    driver.check(
        "the web view is freed with the last handle",
        driver.until(|_| native::watched_is_gone()),
        (),
    );
    let events: Vec<_> = LOG
        .since(start)
        .into_iter()
        // What it had, it lets go of.
        .filter(|event| {
            !matches!(
                event,
                Event::SelectionChanged(false) | Event::FocusChanged(false)
            )
        })
        .collect();
    driver.check("and reports nothing after that", events.is_empty(), &events);
}
