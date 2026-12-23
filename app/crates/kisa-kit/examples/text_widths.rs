//! Sets Rune's text widths and line breaks against Chromium's, taken from the
//! reference screenshots' JSON:
//!
//!   cargo run -p kisa-kit --example text_widths

use kisa_kit::font::{self, medium, px, semibold, tabular, tight, wide};
use kisa_kit::{Look, Motion, Theme, fonts, window_root};
use rune::{App, AppSpec, ColorScheme, Cx, El, Env, TextStyle, col, text};

/// Text, style, and its width in the Electron app.
const LINES: &[(&str, TextStyle, f32)] = &[
    ("Toggle sidebar", font::SM, 93.66),
    ("Keyboard shortcuts", font::SM, 124.27),
    ("Previous conversation", font::SM, 139.98),
    ("Expand or collapse selected message", font::SM, 241.57),
    ("Reload mailbox or search results", font::SM, 208.58),
    ("Cancel schedule and move to Stash", font::SM, 228.77),
    ("Use “jonas” as typed", font::SM, 131.32),
    ("maya@fernhill.example", font::SM, 148.46),
    ("All accounts", font::SM, 78.6),
    ("maya@fernhill.example", font::LIST, 137.86),
    ("jonas@harborcoffee.example", font::LIST, 171.71),
    ("letters@quillandstem.example", font::LIST, 178.91),
    ("maya.lindqvist@gmail.example", px(11.0, 17.875), 154.56),
    ("Replying to Jonas Aalto", font::XS, 130.19),
    ("Gestern, 11:23", tabular(font::XS), 80.95),
    ("16:17", tabular(font::XS), 32.37),
    ("9:23", tabular(font::XS), 25.16),
    ("Inbox", medium(font::SM), 36.53),
    ("maya@fernhill.example", medium(font::SM), 152.52),
    ("No templates yet", tight(medium(font::SM)), 106.65),
    ("Maya Lindqvist", medium(font::LIST), 91.46),
    ("Havsbadet Swim Club", medium(font::LIST), 133.53),
    ("jonas@harborcoffee.example", medium(font::LIST), 176.77),
    // The recorded box less its own padding, 6 and 10.
    ("Keep current account", medium(font::XS_RELAXED), 120.04),
    ("Subject", medium(font::XS_RELAXED), 43.21),
    ("Maya Lindqvist", medium(font::XS_RELAXED), 84.42),
    ("16:17", tabular(medium(font::XS)), 33.0),
    ("Rebrand: round two feedback", semibold(font::SM), 198.54),
    (
        "Type Notes, issue 48: the quiet return of the serif",
        semibold(font::SM),
        326.99,
    ),
    (
        "The Sunday Long Read: what the tide leaves behind",
        semibold(font::SM),
        343.84,
    ),
    (
        "Your home insurance renews on 1 January",
        semibold(font::SM),
        278.76,
    ),
    ("Kisa", tight(semibold(font::SM)), 27.34),
    ("Theo Marchetti", semibold(font::LIST), 93.05),
    ("The Sunday Long Read", semibold(font::LIST), 140.91),
    // Likewise: a border of 1 and 6 of padding.
    ("PDF", wide(semibold(px(10.0, 13.333))), 20.37),
];

/// Text that wraps: its box's width and its number of lines there.
const PARAGRAPHS: &[(&str, f32, f32)] = &[
    (
        "Show a system notification when new unread mail arrives for this account.",
        443.0,
        2.0,
    ),
    (
        "Show the labels your mail service assigns itself, such as Inbox, Sent and Important, on threads from this account.",
        443.0,
        2.0,
    ),
    (
        "Shown as who mail from this account is from. Leave it empty to send with the address alone.",
        247.0,
        3.0,
    ),
    (
        "Sign out and delete everything stored for this account on this device.",
        389.67,
        2.0,
    ),
    (
        "Keep Kisa running in the system tray after closing the window so mail notifications continue.",
        443.0,
        2.0,
    ),
    (
        "Wait this long before a message leaves, so you can take it back. Quitting Kisa sends it at once.",
        365.55,
        2.0,
    ),
];

const PARAGRAPH: TextStyle = px(14.0, 19.25);

fn view(_: &(), cx: &mut Cx<()>) -> El {
    let look = Look {
        theme: Theme::light(),
        motion: Motion::new(true, false),
        ..Look::read(cx, ColorScheme::Light, true)
    };
    let lines = LINES
        .iter()
        .enumerate()
        .map(|(place, (words, style, _))| text(*words).font(*style).key(format!("line-{place}")));
    let paragraphs = PARAGRAPHS
        .iter()
        .enumerate()
        .map(|(place, (words, width, _))| {
            text(*words)
                .font(PARAGRAPH)
                .wrap()
                .w(*width)
                .key(format!("paragraph-{place}"))
        });
    let base = col().items_start().children(lines).children(paragraphs);
    window_root(cx, look, base, [])
}

fn main() {
    let size = (900.0, 1400.0);
    let mut rt = App::new(fonts::with_fonts(AppSpec::without_init("Text", size, view)))
        .with_state(())
        .headless_runtime(size, Env::new(false, 2.0));
    rt.frame(0.1);

    let elements = rt.elements();
    let measured = |key: String| {
        elements
            .iter()
            .find(|e| e.key.as_deref() == Some(key.as_str()))
            .map_or([f32::NAN; 4], |e| e.rect)
    };

    let mut worst = [(0.0_f32, ""); 3];
    for (place, (words, style, expected)) in LINES.iter().enumerate() {
        let width = measured(format!("line-{place}"))[2];
        let error = (width - expected).abs();
        println!(
            "{:>4} {:>3} {expected:>8.2} {width:>8.2} {error:>6.2}  {words}",
            style.size, style.weight
        );
        let slot = match style.weight as u16 {
            400 => 0,
            500 => 1,
            _ => 2,
        };
        if error > worst[slot].0 {
            worst[slot] = (error, words);
        }
    }
    for (weight, (error, words)) in ["400", "500", "600"].iter().zip(worst) {
        println!("weight {weight}: at most {error:.2} pt off, {words:?}");
    }

    let mut wrong = 0;
    for (place, (words, width, expected)) in PARAGRAPHS.iter().enumerate() {
        let lines = measured(format!("paragraph-{place}"))[3] / PARAGRAPH.line_height;
        wrong += usize::from((lines - expected).abs() > 0.05);
        println!("{width:>6.1} wide, {expected} lines, here {lines:.2}: {words}");
    }
    println!(
        "{wrong} of {} paragraphs break differently",
        PARAGRAPHS.len()
    );
}
