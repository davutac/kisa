//! The outside of the example on Linux: real input through `xdotool`, as X11 delivers it, and the
//! programs that draw messages. It needs a display of its own, such as `xvfb-run` gives.

use std::cell::RefCell;
use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;

use kisa_message_view::protocol::{Order, Size, write_order};

pub struct Window;

/// Where the message is in the window, as Rune last said.
pub static FRAME: Mutex<Option<[f32; 4]>> = Mutex::new(None);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mods {
    None,
    Command,
}

impl Mods {
    pub const fn empty() -> Self {
        Self::None
    }
}

pub fn window(_: &str) -> Window {
    Window
}

pub fn keep_in_front(_: &Window) {}

pub fn web_view(_: &Window) -> Option<()> {
    FRAME.lock().expect("a frame").map(|_| ())
}

pub fn describe(_: &Window) -> String {
    format!(
        "frame={:?} processes={:?}",
        FRAME.lock().expect("a frame"),
        descendants()
    )
}

pub fn message_frame(_: &Window) -> [f64; 4] {
    FRAME
        .lock()
        .expect("a frame")
        .expect("a message on screen")
        .map(f64::from)
}

fn xdotool(arguments: &[&str]) {
    let done = Command::new("xdotool")
        .args(arguments)
        .status()
        .expect("xdotool is installed");
    assert!(done.success(), "xdotool {arguments:?}");
}

/// There is no window manager, so the window is at the display's corner and is given the keyboard.
pub fn focus_window() {
    let found = Command::new("xdotool")
        .args([
            "search",
            "--sync",
            "--onlyvisible",
            "--name",
            super::driver::TITLE,
        ])
        .output()
        .expect("xdotool is installed");
    let found = String::from_utf8_lossy(&found.stdout).into_owned();
    let window = found.lines().next().expect("the example's window");
    xdotool(&["windowmove", "--sync", window, "0", "0"]);
    xdotool(&["windowfocus", "--sync", window]);
}

pub fn hover(x: f64, y: f64) {
    xdotool(&["mousemove", &format!("{x:.0}"), &format!("{y:.0}")]);
}

pub fn click(_: &Window, x: f64, y: f64) {
    hover(x, y);
    xdotool(&["click", "1"]);
}

pub fn drag(from: (f64, f64), to: (f64, f64)) {
    hover(from.0, from.1);
    xdotool(&["mousedown", "1"]);

    for step in 1..=4 {
        let part = f64::from(step) / 4.0;
        std::thread::sleep(std::time::Duration::from_millis(30));
        hover(
            from.0 + (to.0 - from.0) * part,
            from.1 + (to.1 - from.1) * part,
        );
    }

    xdotool(&["mouseup", "1"]);
}

pub fn key(_: &Window, characters: &str, _: u16, mods: Mods) {
    let name = match characters {
        "\t" => "Tab",
        "\r" => "Return",
        other => other,
    };
    let command = if mods == Mods::Command { "ctrl+" } else { "" };
    xdotool(&["key", &format!("{command}{name}")]);
}

/// Four notches of a wheel. The signs are the Mac's: down is negative.
pub fn wheel(x: f64, y: f64, dx: f64, dy: f64) {
    let button = match (dx.abs() > dy.abs(), dx < 0.0, dy < 0.0) {
        (true, true, _) => "7",
        (true, false, _) => "6",
        (false, _, true) => "5",
        (false, _, false) => "4",
    };
    hover(x, y);
    xdotool(&["click", "--repeat", "4", "--delay", "40", button]);
}

pub fn copied_text() -> Option<String> {
    let copied = Command::new("xclip")
        .args(["-selection", "clipboard", "-out"])
        .output()
        .ok()?;
    copied
        .status
        .success()
        .then(|| String::from_utf8_lossy(&copied.stdout).into_owned())
}

/// Every process below this one, with its name.
fn descendants() -> Vec<(u32, String)> {
    let mut all = Vec::new();

    for entry in std::fs::read_dir("/proc").expect("/proc").flatten() {
        let Some(id) = entry.file_name().to_str().and_then(|id| id.parse().ok()) else {
            continue;
        };
        let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else {
            continue;
        };
        let (Some(open), Some(close)) = (stat.find('('), stat.rfind(')')) else {
            continue;
        };
        let mut rest = stat[close + 2..].split(' ');
        let is_over = rest.next() == Some("Z");
        let parent: u32 = rest.next().and_then(|id| id.parse().ok()).unwrap_or(0);

        if !is_over {
            all.push((id, parent, stat[open + 1..close].to_owned()));
        }
    }

    let mut found = vec![std::process::id()];
    let mut names = Vec::new();
    let mut next = 0;

    while next < found.len() {
        for (id, parent, name) in &all {
            if *parent == found[next] {
                found.push(*id);
                names.push((*id, name.clone()));
            }
        }

        next += 1;
    }

    names
}

fn page_processes() -> Vec<u32> {
    descendants()
        .into_iter()
        .filter(|(_, name)| name.starts_with("WebKitWebProces"))
        .map(|(id, _)| id)
        .collect()
}

/// Whether the program that draws messages keeps its pages away from the system.
pub fn is_confined() -> bool {
    descendants().iter().any(|(_, name)| name == "bwrap")
}

pub fn end_web_process(_: &Window) -> bool {
    let processes = page_processes();

    for process in &processes {
        let _ = Command::new("kill")
            .args(["-9", &process.to_string()])
            .status();
    }

    !processes.is_empty()
}

/// Ends the programs that draw messages themselves.
pub fn end_programs() {
    for (id, name) in descendants() {
        if name.starts_with("kisa-message-vi") {
            let _ = Command::new("kill").args(["-9", &id.to_string()]).status();
        }
    }
}

pub fn watch(_: &Window) {}

pub fn watched_is_gone() -> bool {
    page_processes().is_empty()
}

thread_local! {
    static OTHERS: RefCell<Vec<Child>> = const { RefCell::new(Vec::new()) };
}

fn order(program: &mut Child, order: &Order) {
    let to = program.stdin.as_mut().expect("its orders");
    write_order(to, order).expect("an order");
}

fn load(program: &mut Child, load: u64, html: String) {
    order(
        program,
        &Order::Load {
            view: 1,
            load,
            html,
            script: String::new(),
            images: true,
        },
    );
}

/// Loads `html` in a program of its own that has `rules` in place of Kisa's, or none that matter.
pub fn load_unprotected(_: &Window, html: String, rules: Option<String>, directory: &Path) {
    let rules = rules.unwrap_or_else(|| {
        r#"[{"trigger": {"url-filter": "^never:"}, "action": {"type": "block"}}]"#.to_owned()
    });
    let beside = std::env::current_exe().expect("this example");
    let program = beside
        .ancestors()
        .skip(1)
        .map(|folder| folder.join("kisa-message-view"))
        .find(|path| path.exists())
        .expect("kisa-message-view is built");
    let mut program = Command::new(program)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("a program for the page");
    let mut answers = program.stdout.take().expect("its answers");
    std::thread::spawn(move || {
        let mut bytes = [0; 1 << 16];
        while answers.read(&mut bytes).is_ok_and(|count| count > 0) {}
    });
    order(
        &mut program,
        &Order::Rules {
            directory: directory.to_string_lossy().into_owned(),
            blocked: rules.clone(),
            images: rules,
        },
    );
    order(
        &mut program,
        &Order::Open {
            view: 1,
            size: Size {
                width: 600,
                height: 512,
                scale: 1.0,
            },
        },
    );
    load(&mut program, 1, html);
    OTHERS.with_borrow_mut(|others| others.push(program));
}

pub fn reload_unprotected(html: String) {
    OTHERS.with_borrow_mut(|others| load(others.last_mut().expect("a plain page"), 2, html));
}

pub fn drop_unprotected() {
    for mut program in OTHERS.take() {
        // The end of its orders ends it.
        drop(program.stdin.take());
        let _ = program.wait();
    }
}

pub fn capture(_: &Window, file: &Path) {
    let _ = Command::new("import")
        .args(["-window", "root"])
        .arg(file)
        .status();
}
