//! The program: orders come in on one thread, GTK runs on the main one, and answers leave on a
//! third, so that neither side ever waits for the other's drawing.

mod filters;
mod input;
mod stage;

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufReader, BufWriter};
use std::os::fd::AsFd;
use std::process::{Command, ExitCode, Stdio};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};

use glib::MainContext;
use kisa_message_view::protocol::{
    Answer, Order, Report, View, read_order, write_report, write_strip,
};

use filters::Filters;
use stage::Stage;

/// Kisa starts one of these for messages in the light, and one for those in the dark, because GTK
/// knows only one of the two at a time.
const DARK: &str = "--dark";

thread_local! {
    static PROGRAM: RefCell<Option<Program>> = const { RefCell::new(None) };
}

struct Program {
    answers: Sender<Answer>,
    filters: Rc<Filters>,
    stages: HashMap<View, Rc<Stage>>,
}

pub fn run() -> ExitCode {
    let Ok((orders, answers)) = take_pipes() else {
        return ExitCode::FAILURE;
    };

    if gtk::init().is_err() {
        return ExitCode::FAILURE;
    }

    if let Some(settings) = gtk::Settings::default() {
        use gtk::prelude::GtkSettingsExt;

        let is_dark = std::env::args().any(|argument| argument == DARK);
        settings.set_gtk_theme_name(Some("Adwaita"));
        settings.set_gtk_application_prefer_dark_theme(is_dark);
        // Text is smoothed in greys: its colours would be wrong on another ground.
        settings.set_gtk_xft_rgba(Some("none"));
        // Kisa gives every size in pixels, so that the system's own scale must not come on top.
        settings.set_gtk_xft_dpi(96 * 1024);
    }

    let (send, receive) = channel();
    std::thread::spawn(move || write_answers(&receive, answers));
    let _ = send.send(Answer::Report(Report::Ready));
    PROGRAM.set(Some(Program {
        answers: send,
        filters: Filters::new(),
        stages: HashMap::new(),
    }));
    std::thread::spawn(move || read_orders(orders));
    gtk::main();
    PROGRAM.take();

    ExitCode::SUCCESS
}

/// Takes the pipes to Kisa for this process alone. WebKit's processes inherit the standard ones,
/// and may write to them.
fn take_pipes() -> io::Result<(File, File)> {
    let orders = File::from(io::stdin().as_fd().try_clone_to_owned()?);
    let answers = File::from(io::stdout().as_fd().try_clone_to_owned()?);
    rustix::stdio::dup2_stdin(File::open("/dev/null")?)?;
    rustix::stdio::dup2_stdout(io::stderr())?;

    Ok((orders, answers))
}

fn read_orders(orders: File) {
    let mut orders = BufReader::new(orders);

    // The pipe ends with Kisa, however Kisa ends.
    while let Ok(Some(order)) = read_order(&mut orders) {
        MainContext::default().invoke(move || {
            PROGRAM.with_borrow_mut(|program| {
                if let Some(program) = program {
                    program.follow(order);
                }
            });
        });
    }

    MainContext::default().invoke(gtk::main_quit);
}

fn write_answers(answers: &Receiver<Answer>, to: File) {
    let mut to = BufWriter::new(to);

    while let Ok(answer) = answers.recv() {
        let written = match &answer {
            Answer::Report(report) => write_report(&mut to, report),
            Answer::Strip(strip) => write_strip(&mut to, strip),
        };

        if written.is_err() {
            return;
        }
    }
}

impl Program {
    fn follow(&mut self, order: Order) {
        match order {
            Order::Rules {
                directory,
                blocked,
                images,
            } => {
                let answers = self.answers.clone();
                self.filters
                    .install(&directory, &blocked, &images, move || {
                        let _ = answers.send(Answer::Report(Report::RulesFailed));
                    });
            }
            Order::Open { view, size } => {
                let filters = Rc::clone(&self.filters);
                let stage = Stage::new(view, size, filters, self.answers.clone(), is_confined());
                self.stages.insert(view, stage);
            }
            Order::Close { view } => {
                if let Some(stage) = self.stages.remove(&view) {
                    stage.close();
                }
            }
            Order::Load {
                view,
                load,
                html,
                script,
                images,
            } => self.on(view, |stage| stage.load(load, html, script, images)),
            Order::Size { view, size } => self.on(view, |stage| stage.resize(size)),
            Order::Show { view, top } => self.on(view, |stage| stage.show(top)),
            Order::Next { view } => self.on(view, Stage::next),
            Order::Run { view, call, script } => {
                self.on(view, |stage| stage.run(call, &script));
            }
            Order::Pointer { view, pointer } => {
                self.on(view, |stage| stage.pointer(pointer));
            }
            Order::Focus { view, focused } => self.on(view, |stage| stage.focus(focused)),
        }
    }

    fn on(&self, view: View, act: impl FnOnce(&Rc<Stage>)) {
        if let Some(stage) = self.stages.get(&view) {
            act(stage);
        }
    }
}

/// Whether WebKit can lock its page processes in. It uses `bubblewrap` for that, and gives up on the
/// whole program where the system does not let it.
fn is_confined() -> bool {
    thread_local! {
        static CONFINED: bool = Command::new("bwrap")
            .args(["--ro-bind", "/", "/", "--unshare-all", "--proc", "/proc", "true"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success());
    }

    CONFINED.with(|confined| *confined)
}
