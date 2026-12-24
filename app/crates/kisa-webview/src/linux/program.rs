//! The programs that draw messages, one for each look: starting them, talking to them, and what
//! happens when one ends.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{BufReader, BufWriter};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::rc::{Rc, Weak};
use std::sync::mpsc::{Receiver, Sender, channel};

use kisa_message_view::protocol::{
    Answer, Barrier, Order, Report, View as Number, read_answer, write_order,
};
use rune::Tx;

use super::view::View;
use crate::document::{Appearance, Images};
use crate::main_thread::on_main;
use crate::rules::content_rules;

const NAME: &str = "kisa-message-view";

enum Slot {
    Idle,
    Running {
        orders: Sender<Order>,
        run: u64,
        is_ready: bool,
    },
    /// It could not be started, or ended before it said it was ready: WebKitGTK is missing.
    Broken,
}

struct Programs {
    /// By [`Appearance`].
    slots: [Slot; 2],
    runs: u64,
    views: HashMap<Number, Weak<View>>,
    last_number: Number,
    rules: Option<PathBuf>,
    kept_in: Option<Barrier>,
}

thread_local! {
    static PROGRAMS: RefCell<Programs> = RefCell::new(Programs {
        slots: [Slot::Idle, Slot::Idle],
        runs: 0,
        views: HashMap::new(),
        last_number: 0,
        rules: None,
        kept_in: None,
    });
}

pub(super) fn set_rules_directory(directory: PathBuf) {
    PROGRAMS.with_borrow_mut(|programs| programs.rules = Some(directory));
}

/// Starts the program for messages of this look, unless it runs. False where it cannot run.
pub(crate) fn start(look: Appearance) -> bool {
    PROGRAMS.with_borrow_mut(|programs| {
        match programs.slots[look as usize] {
            Slot::Running { .. } => return true,
            Slot::Broken => return false,
            Slot::Idle => {}
        }

        programs.runs += 1;
        let run = programs.runs;
        let directory = programs
            .rules
            .clone()
            .unwrap_or_else(|| std::env::temp_dir().join("kisa-message-rules"));
        let slot = match launch(look, run, &directory) {
            Some(orders) => {
                let rules = |images| content_rules(images).to_owned();
                let _ = orders.send(Order::Rules {
                    directory: directory.to_string_lossy().into_owned(),
                    blocked: rules(Images::Blocked),
                    images: rules(Images::AllowedOverHttps),
                });
                Slot::Running {
                    orders,
                    run,
                    is_ready: false,
                }
            }
            None => Slot::Broken,
        };
        let is_running = matches!(slot, Slot::Running { .. });
        programs.slots[look as usize] = slot;
        is_running
    })
}

pub(crate) fn describe() -> String {
    PROGRAMS.with_borrow(|programs| format!("kept in by {:?}", programs.kept_in))
}

/// An order for a program that has ended is dropped: its views are opened again in the next one.
pub(super) fn send(look: Appearance, order: Order) {
    PROGRAMS.with_borrow(|programs| {
        if let Slot::Running { orders, .. } = &programs.slots[look as usize] {
            let _ = orders.send(order);
        }
    });
}

/// A number never used before, under which answers find this view.
pub(super) fn register(view: &Rc<View>) -> Number {
    PROGRAMS.with_borrow_mut(|programs| {
        programs.last_number += 1;
        let number = programs.last_number;
        programs.views.insert(number, Rc::downgrade(view));
        number
    })
}

pub(super) fn forget(number: Number) {
    PROGRAMS.with_borrow_mut(|programs| programs.views.remove(&number));
}

fn launch(look: Appearance, run: u64, rules: &Path) -> Option<Sender<Order>> {
    let mut command = Command::new(path()?);
    command.arg("--rules").arg(rules);

    if look == Appearance::Dark {
        command.arg("--dark");
    }

    let mut child = command
        // Kisa counts in pixels.
        .env("GDK_SCALE", "1")
        // Drawn with the processor: the picture has to leave the program anyway.
        .env("WEBKIT_DISABLE_DMABUF_RENDERER", "1")
        // WebKit needs one to compile the rules, and the program may write nowhere else.
        .env("TMPDIR", rules)
        // Kisa names the message for screen readers itself.
        .env("NO_AT_BRIDGE", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        // WebKit may quote a message there.
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let to = child.stdin.take()?;
    let (send, orders) = channel();

    std::thread::Builder::new()
        .name("message-orders".to_owned())
        .spawn(move || write(&orders, BufWriter::new(to)))
        .ok()?;
    std::thread::Builder::new()
        .name("message-answers".to_owned())
        .spawn(move || listen(look, run, child))
        .ok()?;

    Some(send)
}

/// Beside the app, or among the files of an installed one. Cargo puts examples one folder further
/// down than programs.
fn path() -> Option<PathBuf> {
    let app = std::env::current_exe().ok()?;
    let folder = app.parent()?;
    let mut places = vec![folder.join(NAME)];

    if let Some(above) = folder.parent() {
        places.push(above.join("share/kisa-app").join(NAME));

        if cfg!(debug_assertions) {
            places.push(above.join(NAME));
        }
    }

    places.into_iter().find(|path| path.exists())
}

/// Ends with the program's slot, and closes the pipe, which ends the program.
fn write(orders: &Receiver<Order>, mut to: BufWriter<std::process::ChildStdin>) {
    while let Ok(order) = orders.recv() {
        if write_order(&mut to, &order).is_err() {
            return;
        }
    }
}

fn listen(look: Appearance, run: u64, mut child: Child) {
    if let Some(from) = child.stdout.take() {
        let mut from = BufReader::with_capacity(1 << 20, from);

        while let Ok(Some(answer)) = read_answer(&mut from) {
            on_main(move |tx| deliver(look, run, answer, tx));
        }
    }

    // Either it has ended, or it writes nonsense and must.
    let _ = child.kill();
    let _ = child.wait();
    on_main(move |tx| {
        tx.live_only();
        ended(look, run);
    });
}

fn deliver(look: Appearance, run: u64, answer: Answer, tx: &mut Tx) {
    let number = match &answer {
        Answer::Report(Report::Ready { kept_in }) => {
            tx.live_only();
            return PROGRAMS.with_borrow_mut(|programs| {
                programs.kept_in = *kept_in;

                if let Slot::Running {
                    run: current,
                    is_ready,
                    ..
                } = &mut programs.slots[look as usize]
                    && *current == run
                {
                    *is_ready = true;
                }
            });
        }
        Answer::Report(Report::RulesFailed) => {
            tx.live_only();
            return views_of(look).iter().for_each(|view| view.rules_failed());
        }
        Answer::Report(
            Report::Shown { view, .. }
            | Report::Said { view, .. }
            | Report::Result { view, .. }
            | Report::Pressed { view, .. }
            | Report::Stopped { view }
            | Report::Drawn { view },
        ) => *view,
        Answer::Strip(strip) => strip.view,
    };
    let view = PROGRAMS.with_borrow(|programs| programs.views.get(&number)?.upgrade());

    match view {
        Some(view) => view.receive(answer, tx),
        None => tx.live_only(),
    }
}

fn ended(look: Appearance, run: u64) {
    let was_ready = PROGRAMS.with_borrow_mut(|programs| {
        let slot = &mut programs.slots[look as usize];

        match slot {
            Slot::Running {
                run: current,
                is_ready,
                ..
            } if *current == run => {
                let was_ready = *is_ready;
                *slot = if was_ready { Slot::Idle } else { Slot::Broken };
                Some(was_ready)
            }
            _ => None,
        }
    });

    if let Some(was_ready) = was_ready {
        for view in views_of(look) {
            view.program_ended(was_ready);
        }
    }
}

fn views_of(look: Appearance) -> Vec<Rc<View>> {
    PROGRAMS.with_borrow(|programs| {
        programs
            .views
            .values()
            .filter_map(Weak::upgrade)
            .filter(|view| view.look() == look)
            .collect()
    })
}
