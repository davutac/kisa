//! A message on the systems where Rune hears the pointer, the wheel and the keyboard first. This
//! passes on what the message needs. The page's half of it is `scripts/hosted.js`.

use std::cell::Cell;
use std::rc::Weak;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use rune::{
    ClipboardContent, Cursor, Drag, DragHandler, El, GesturePhase, Key, KeyEvent, Phase,
    PointerHandler, PopupItem, PopupMenu, Tx, WheelEvent, WheelHandler,
};
use serde_json::Value;

use crate::document::{Script, ScriptError, ScriptValue};
use crate::event::Event;
use crate::keys::PageFocus;
use crate::main_thread::on_main;
use crate::scroll::Target;
use crate::source::{literal, source};
use crate::state::State;

/// What the keyboard, the wheel and the pointer ask of the page.
const HOSTED: &str = include_str!("scripts/hosted.js");

pub(crate) type Done = Box<dyn FnOnce(Result<ScriptValue, ScriptError>, &mut Tx)>;

/// What the pointer does over the message.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Act {
    Move,
    Press,
    Release,
    Leave,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Button {
    #[default]
    None,
    Left,
    Middle,
}

#[derive(Clone, Copy)]
pub(crate) struct Pointed {
    pub act: Act,
    /// In points, from the message's top left corner.
    pub at: (f32, f32),
    /// The one it is about, or for a move the one held down.
    pub button: Button,
    pub clicks: u32,
    pub shift: bool,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum PageCursor {
    #[default]
    Arrow,
    Link,
    Text,
}

#[derive(Default)]
pub(crate) struct Input {
    cursor: Cell<PageCursor>,
    pointer: Cell<(f32, f32)>,
    has_focus: Cell<bool>,
    /// The page has let go of the keyboard, and Rune is still to be told.
    is_leaving: Arc<AtomicBool>,
    wheel: Cell<Option<Target>>,
}

impl Input {
    pub fn has_focus(&self) -> bool {
        self.has_focus.get()
    }
}

/// A page that is drawn and scripted elsewhere.
pub(crate) trait Hosted: 'static {
    fn this(&self) -> Weak<Self>;
    fn state(&self) -> &State;
    fn input(&self) -> &Input;
    fn placed(&self, place: [f32; 4], tx: &mut Tx);
    fn point(&self, pointed: Pointed);
    /// Tells the page whether it has the keyboard, as [`Input::has_focus`] has it.
    fn tell_focus(&self);
    /// Runs a line of Kisa's own that has no result.
    fn call(&self, line: &str);
    /// Runs `body`, which returns its result as JSON text.
    fn ask(&self, name: &'static str, body: String, done: Done);
}

/// All scripts a document is loaded with.
pub(crate) fn scripts(document: &[Script]) -> String {
    format!("{HOSTED}{}", source(document))
}

pub(crate) fn listening<H: Hosted>(page: &H, host: El) -> El {
    let view = page.this();
    let host = host.on_layout_any(move |place, tx| with(&view, |view| view.placed(place, tx)));
    let view = page.this();
    let host = host.on_pointer_move_any(move |event, tx| {
        tx.live_only();
        with(&view, |view| {
            if !event.pressing {
                point(view, Act::Move, (event.x, event.y), Button::None, 0, tx);
            }
        });
    });
    let view = page.this();
    let host = host.on_hover_change_any(move |is_over, tx| {
        tx.live_only();
        with(&view, |view| {
            if !is_over {
                let at = view.input().pointer.get();
                point(view, Act::Leave, at, Button::None, 0, tx);
            }
        });
    });
    let view = page.this();
    let host = host.on_drag_handler(DragHandler::any(move |event: &mut Drag, tx: &mut Tx| {
        with(&view, |view| drag(view, event, tx));
    }));
    let view = page.this();
    let host = host.on_secondary_press_local_handler(PointerHandler::any(move |at, tx| {
        with(&view, |view| menu(view, (at.window_x, at.window_y), tx));
    }));
    let view = page.this();
    let host = host.on_wheel_handler(WheelHandler::any(move |event, tx| {
        view.upgrade().is_some_and(|view| wheel(&*view, event, tx))
    }));
    let view = page.this();
    let host = host
        .key(key_of(&view))
        .focusable(true)
        .no_focus_ring()
        .on_focus_change_any(move |has_focus, tx| {
            tx.live_only();
            with(&view, |view| {
                view.input().is_leaving.store(false, Relaxed);
                focus_changed(view, has_focus);
            });
        });
    let view = page.this();
    let host =
        host.on_key_any(move |event, tx| view.upgrade().is_some_and(|view| key(&*view, event, tx)));

    match page.input().cursor.get() {
        PageCursor::Arrow => host.cursor(Cursor::Default),
        PageCursor::Text => host.cursor(Cursor::Text),
        // Anywhere else the wheel button scrolls the conversation.
        PageCursor::Link => {
            let view = page.this();
            let press = move |tx: &mut Tx| {
                tx.live_only();
                with(&view, |view| {
                    view.state().emit(Event::Pressed);
                    let at = view.input().pointer.get();
                    point(view, Act::Press, at, Button::Middle, 1, tx);
                    point(view, Act::Release, at, Button::Middle, 1, tx);
                });
            };
            host.cursor(Cursor::Pointer)
                .on_middle_press(rune::TxHandler::any(press))
        }
    }
}

/// What Rune finds the message by.
fn key_of<H: Hosted>(view: &Weak<H>) -> String {
    format!("message-page-{:p}", view.as_ptr())
}

fn focus_changed<H: Hosted>(view: &H, has_focus: bool) {
    if view.input().has_focus.replace(has_focus) != has_focus {
        view.tell_focus();
        view.state().emit(Event::FocusChanged(has_focus));
    }
}

fn point<H: Hosted>(view: &H, act: Act, at: (f32, f32), button: Button, clicks: u32, tx: &Tx) {
    view.input().pointer.set(at);
    view.point(Pointed {
        act,
        at,
        button,
        clicks,
        shift: tx.mods().shift,
    });
}

fn drag<H: Hosted>(view: &H, drag: &Drag, tx: &mut Tx) {
    let act = match drag.phase {
        Phase::Down => {
            view.state().emit(Event::Pressed);

            // A press gives the message the keyboard. Where it was just let go, Rune may not have
            // taken it yet: it would not report the press, and then take it after all.
            view.input().is_leaving.store(false, Relaxed);
            tx.focus(key_of(&view.this()), false);
            focus_changed(view, true);

            Act::Press
        }
        Phase::Move => Act::Move,
        Phase::Up => Act::Release,
    };

    tx.live_only();
    point(view, act, (drag.x, drag.y), Button::Left, drag.clicks, tx);
}

/// Copy and Select All, on selected text only, as on the Mac.
fn menu<H: Hosted>(view: &H, at: (f32, f32), tx: &mut Tx) {
    view.state().emit(Event::Pressed);

    if !view.state().has_selection.get() {
        return;
    }

    let menu = PopupMenu::new()
        .item(PopupItem::new("copy", "Copy"))
        .separator()
        .item(PopupItem::new("select-all", "Select All"));
    let view = view.this();

    tx.popup_menu_erased(menu, at, move |_, picked, tx| {
        tx.live_only();
        with(&view, |view| match picked {
            Some("copy") => copy(view),
            Some("select-all") => select_all(view),
            _ => {}
        });
    });
}

/// Whether the message takes this part of a gesture. A gesture stays where it began; the notches of
/// a wheel each stand alone.
fn wheel<H: Hosted>(view: &H, event: WheelEvent, tx: &mut Tx) -> bool {
    let kept = &view.input().wheel;
    let (dx, dy) = (f64::from(event.dx), f64::from(event.dy));
    let is_gesture = event.precise && !event.notch;
    let at = format!("{:.1}, {:.1} - window.scrollY", event.x, event.y);

    if is_gesture && event.phase == GesturePhase::Began {
        kept.set(None);
    }

    let known = kept.get().filter(|_| is_gesture);
    let target = known.unwrap_or_else(|| {
        if view.state().reach.get().takes(dx, dy) {
            Target::Page
        } else {
            Target::Rune
        }
    });

    if is_gesture && (dx != 0.0 || dy != 0.0) {
        kept.set(Some(target));
    }

    if target == Target::Page {
        tx.live_only();
        view.call(&format!(
            "globalThis.kisaScroll?.({at}, {}, {})",
            -event.dx, -event.dy
        ));
    }

    // The list moves the message under a pointer that stays still, which the page does not see.
    if !is_gesture || event.phase != GesturePhase::Moved {
        view.call(&format!("globalThis.kisaProbe?.({at})"));
    }

    target == Target::Page
}

fn key<H: Hosted>(view: &H, event: &KeyEvent, tx: &mut Tx) -> bool {
    let state = view.state();
    let mods = event.mods;
    let is_plain = !mods.cmd && !mods.ctrl && !mods.logo;
    let focus = state.focus.get();
    let extends = is_plain && mods.shift && state.has_selection.get();
    let is_command = |key| event.is_command(key) && !mods.shift && !mods.alt;

    match &event.key {
        Key::Tab if is_plain => {
            view.call(&format!("globalThis.kisaStep?.({})", mods.shift));
        }
        Key::Enter if is_plain && focus == PageFocus::Link => {
            view.call("globalThis.kisaPress?.()");
        }
        Key::Left if extends => view.call("globalThis.kisaExtend?.('left', 'character')"),
        Key::Right if extends => view.call("globalThis.kisaExtend?.('right', 'character')"),
        Key::Up if extends => view.call("globalThis.kisaExtend?.('backward', 'line')"),
        Key::Down if extends => view.call("globalThis.kisaExtend?.('forward', 'line')"),
        _ if is_command('c') && state.has_selection.get() => copy(view),
        _ if is_command('a') => select_all(view),
        // A control the sender placed keeps its keys, so none starts a command of Kisa's.
        _ if focus == PageFocus::Control => {}
        _ => {
            state.emit(Event::KeyForwarded);
            return false;
        }
    }

    tx.live_only();
    true
}

pub(crate) fn select_all<H: Hosted>(view: &H) {
    view.call("globalThis.kisaSelectAll?.()");
}

pub(crate) fn copy<H: Hosted>(view: &H) {
    let script = Script::new("selected", "return globalThis.kisaSelected?.() ?? null;");
    let view_after = view.this();

    run(view, &script, &[], move |result, tx| {
        let Ok(ScriptValue::Text(selected)) = result else {
            return;
        };

        if let Ok((words, html)) = serde_json::from_str::<(String, String)>(&selected) {
            tx.copy_rich(ClipboardContent::new(words).with_html(html));
            with(&view_after, |view| view.state().emit(Event::Copied));
        }
    });
}

pub(crate) fn run<H: Hosted>(
    view: &H,
    script: &Script,
    arguments: &[(&str, ScriptValue)],
    done: impl FnOnce(Result<ScriptValue, ScriptError>, &mut Tx) + 'static,
) {
    let names: Vec<_> = arguments.iter().map(|(name, _)| *name).collect();
    let values: Vec<_> = arguments.iter().map(|(_, value)| written(value)).collect();
    let body = format!(
        "const value = await (async ({}) => {{\n{}\n}})({});\n\
         return JSON.stringify(value === undefined ? null : value);",
        names.join(", "),
        script.body,
        values.join(", ")
    );

    view.ask(script.name, body, Box::new(done));
}

/// What [`Hosted::ask`] got back, if the script came to its end.
pub(crate) fn answered(
    name: &'static str,
    value: Option<&str>,
) -> Result<ScriptValue, ScriptError> {
    value
        .and_then(|value| plain(serde_json::from_str(value).ok()?))
        .ok_or(ScriptError::Failed(name))
}

pub(crate) fn release_focus<H: Hosted>(view: &H) {
    if view.input().has_focus.replace(false) {
        view.tell_focus();
        view.state().emit(Event::FocusChanged(false));
        let is_leaving = Arc::clone(&view.input().is_leaving);
        is_leaving.store(true, Relaxed);
        on_main(move |tx| {
            // A press may have taken the keyboard back meanwhile, or something else has it.
            if is_leaving.swap(false, Relaxed) {
                tx.blur();
            }
        });
    }
}

/// Takes what the page's scripts report. Whether the message has to be drawn anew for it.
pub(crate) fn hear<H: Hosted>(view: &H, message: &str) -> bool {
    let Ok(Value::Array(message)) = serde_json::from_str(message) else {
        return false;
    };
    let Some(message) = message.into_iter().map(plain).collect::<Option<Vec<_>>>() else {
        return false;
    };

    if let [ScriptValue::Text(kind), ScriptValue::Text(cursor)] = message.as_slice()
        && kind == "cursor"
    {
        let cursor = match cursor.as_str() {
            "link" => PageCursor::Link,
            "text" => PageCursor::Text,
            _ => PageCursor::Arrow,
        };

        return view.input().cursor.replace(cursor) != cursor;
    }

    view.state().receive(&message);
    false
}

fn with<H: Hosted>(view: &Weak<H>, act: impl FnOnce(&H)) {
    if let Some(view) = view.upgrade() {
        act(&view);
    }
}

/// `None` for anything but a string, number, boolean or null.
fn plain(value: Value) -> Option<ScriptValue> {
    match value {
        Value::Null => Some(ScriptValue::Null),
        Value::Bool(value) => Some(ScriptValue::Bool(value)),
        Value::Number(value) => value.as_f64().map(ScriptValue::Number),
        Value::String(value) => Some(ScriptValue::Text(value)),
        Value::Array(_) | Value::Object(_) => None,
    }
}

fn written(value: &ScriptValue) -> String {
    match value {
        ScriptValue::Null => "null".to_owned(),
        ScriptValue::Bool(value) => value.to_string(),
        ScriptValue::Number(value) if value.is_finite() => value.to_string(),
        ScriptValue::Number(_) => "NaN".to_owned(),
        ScriptValue::Text(value) => literal(value),
    }
}
