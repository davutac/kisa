# kisa-ui

Every screen of Kisa, its state and its shortcuts. It talks to the rest of the
app only through the traits of `kisa-contracts`, so all of it runs headless on
`kisa-fake`. Read `../kisa-kit/README.md` first: it holds the look, the
components and the rules of motion.

The signatures below are the ones in the code; their rustdoc says more.

## One state, many windows

All windows share one `Ui`:

```rust
ui.data                  // from the engine, the same for every window: accounts, settings, labels, pending, …
ui.main()                // the main window's pages: gate, nav, mailbox, search, reader, compose, …
ui.window(win)           // Option: any window's toasts, confirms, undo, label dialog, held keys
ui.reader(win)           // Option: the conversation a window shows, in the main window or its own
ui.clock                 // the time, the time zone and language; fixed in scenes
ui.prefs                 // what the interface remembers, such as the sidebar's width
ui.keymap                // the shortcuts in use
ui.images                // every picture on screen comes from it
```

Each has a `…_mut`. `window_mut(win)` and `reader_mut(win)` always answer: once
the window or the conversation is gone they give a spare value, because a lens or
an answer may still come.

`win: WindowId` names a window and is `Copy`. `MAIN` is the main one. The same
code serves a conversation in the main window and in its own, so nothing about
conversations, labels, replies or actions on mail may assume `MAIN`; pages of the
main window use it freely. A lens captures it:
`move |ui: &mut Ui| &mut ui.reader_mut(win).reply`.

Views are plain functions. They put overlays (dialogs, menus, popovers) into
`layer`, which `root` lays over the window:

```rust
pub fn view(ui: &Ui, look: Look, cx: &mut Cx<Ui>, layer: &mut Vec<El>) -> El;
pub fn view(ui: &Ui, win: WindowId, look: Look, cx: &mut Cx<Ui>, layer: &mut Vec<El>) -> El;
```

`gate` decides what the main window shows before there is mail: the splash, a
failed start, the login screen. Pages and commands exist only while it is open.

## Asking the engine

```rust
ui.ask(
    win,
    |service, done| service.load_thread(request, done),
    move |ui, reply, tx| { … },   // Reply<T> = Result<T, UserError>
);
ui.ask_bare(win, …);              // for the few calls that cannot fail
ui.after(win, Duration::from_millis(400), move |ui, tx| { … });
let post = ui.poster(win);        // for callbacks of others, such as a web view
```

- `then` runs later, on the UI thread, never inside `ask`. It is told the window
  the question came from, because toasts, focus and motion belong to that
  window's `Tx`; if the window has closed by then it runs with a `Tx` that goes
  nowhere, so whatever must happen still does.
- Check that an answer still matters (same thread, same request number) before
  using it.
- What an ask captures must be `Send`: ids and values, not elements.
- No thread, timer or blocking call lives in this crate.
- Text for people comes from the reply's `UserError` (`error.message()`) or from
  `kisa_contracts::fallback`: `ui.show_error(win, error.message(), tx)`. Keep
  the wording the rest of the app uses.
- Mail, addresses, search text and file names never reach a log or `Debug`.

**Motion.** Rune animates only commits made by input. An answer or event that
adds, removes or moves something on screen calls `tx.animated()`; a page load, a
new mailbox or a restored setting does not. Which is which follows the source.
Something small that appears, goes or swaps fades, and what stands beside it
glides instead of jumping. What people do all day stays still: switching
mailboxes, search results, J and K.

## Events

`events.rs` receives every `KisaEvent` and hands it to the module that owns the
data, `data` first. Modules do not subscribe by themselves.

## Drawing no more than needed

Rune runs the whole view again after every handler, answer and event, unless told
that nothing changed. With hundreds of labels and a long list that is the
interface's largest cost, so:

- **Say when nothing changed.** A handler, answer or event that left everything on
  screen as it was calls `tx.live_only()`. The first sync sends events by the
  hundred, and most are of mail that is not in view: compare before and after, as
  `mailbox::threads_changed` and `data::unread` do.
- **Keep rows.** Rows of the mailbox and the sidebar are in a `memo`, which hands
  back the row of the build before while its version is equal. The version has to
  hold everything the row shows and everything its handlers captured; what is
  missing from it goes stale. `Look::stamp` and `Clock::stamp` stand for the look
  and the day. Nothing in a `memo` may put something on `layer`, because a kept
  row does not run: that is why tooltips are shown by `show_tip`, outside it.
- **Build only rows in view.** The mailbox does it itself, the sidebar's labels
  with `virtual_rows`.
- **Work things out when they change, not when they are drawn.** `data::labels`
  sorts a catalog once, when it arrives.

`RUNE_VERIFY_MEMO=panic` makes a development build draw every kept row anew and
stop at the first that differs. Run the scenes with it after touching a row:

```sh
RUNE_VERIFY_MEMO=panic cargo run -p kisa-ui --features scenes,rune/tooling \
    --example kisa_ui_scenes -- --scene inbox --script input.json --frames 400
```

## Changing mail

Only `mailbox::actions` changes mail:

```rust
actions::act(ui, win, Action::Archive, key, tx);                 // one conversation
actions::act(ui, win, Action::SetUnread(true), keys, tx);        // a selection: Vec<ThreadKey>
actions::confirm_delete_forever(ui, win, key, &subject);         // asks first
actions::copy_one_time_code(ui, win, key, is_unread, |ui, copied, tx| { … });
```

It shows the change at once, sends it, says so in a toast, offers Undo where the
app does, reports what failed, and closes a conversation that is gone.
`mailbox::availability` says what may be done to which.

`data::pending` holds the changes that wait for the server, keyed by account and
thread. They are laid over the cached rows whenever rows are drawn; cached rows
are never edited. So the list, search results, an open conversation, another
window and the sidebar's counts agree, and a refused change goes away by itself:

```rust
ui.data.pending.row(&thread)          // Option<ThreadSummary>: None if it is being deleted
ui.data.pending.open_thread(&thread)  // its labels and places
```

## Who calls whom

| To | Call |
| --- | --- |
| open a conversation from a row or a result | `mailbox::open(ui, key, Where::Preferred, tx)` |
| open one in its own window | `mailbox::open(ui, key, Where::Window, tx)`; the engine then has the app call `windows::open_conversation` |
| close the one a window shows | `reader::close(ui, win, tx)` |
| go to the next or previous one | `mailbox::move_conversation(ui, Direction::Forward, tx)` |
| go to a place, another account, another page | `nav::open`, `nav::open_account`, `nav::toggle_page`, `nav::close_page` |
| reply | `reply::start(ui, win, message_id, action, tx)` |
| send with the setting's delay | `undo::held_send::send(ui, win, held, delay, tx)` |
| create or edit a label | `labels::open_dialog(ui, win, Request { … }, tx)` |
| open settings | `settings::open(ui, Some(Page::Data), tx)` |
| ask a question | `ui.window_mut(win).confirms.ask(Question::new(…))` |
| offer Undo for something else | `undo::offer`, then `undo::settle` |

**After an action.** `mailbox::leaving` moves the selection to the next row, else
the one before, while the conversations are still listed. `reader::close` then
drops the conversation and calls `mailbox::focus_selected`. The main window
closes at once; a conversation's own window waits until the server has agreed, or
nobody could read the failure.

**Leaving what one writes.** `nav` asks `compose::prepare_to_leave` before it
goes anywhere, and `reader::closing` has `reply::closing` save its draft.

**After Undo send.** `held_send` waits until the engine has given the draft back.
A new email goes to `compose::reopen`, which opens the page. A reply is announced
by `reply::expect_draft`; the conversation opens it when `DraftChanged` arrives.

**Dialogs over a message.** A message is a native view above all that Rune draws.
`Ui::is_covered(win)` says whether a dialog blurs the window, and `root` calls
`reader::covered_changed`, which puts a picture in the message's place. A new
kind of dialog is added to `is_covered` and to `hotkeys::top_layer`.

**Focus.** Rune's dialogs, menus and popovers give it back by themselves. Only
closing a conversation needs `mailbox::focus_selected`.

## Shortcuts

`hotkeys` is the only place that reads product keys. `hotkeys::commands` is the
table: name, keys, scope, whether it works in text fields. What is active is read
from the state (`top_layer`), so nothing registers or unregisters. Each command
belongs to one module, which implements

```rust
pub(crate) fn enabled(ui: &Ui, command: Command) -> bool;
pub(crate) fn run(ui: &mut Ui, command: Command, tx: &mut Tx);
```

(`reader` and `reply` take `win` too). Keys, buttons and menus all go through
`hotkeys::run(ui, win, command, tx)`, which checks `enabled` first. A tooltip is
`hotkeys::help(ui, button, "Archive", Command::ThreadArchive, None)`.

`hotkeys::listen(el, win)` makes an element hear shortcuts. `root` puts it on the
window. Rune gives keys to the topmost modal only, so a dialog that has commands
itself, such as Settings, wraps its panel in it too. All others silence the
shortcuts just by being modal. Escape is asked of Rune's widgets first.

A message's web view has its own keyboard. While `hotkeys.message_focused` is set
for the window, the keys of a reply under the message pause, and the view hands
on what it does not use itself.

Nothing in a scroller that can hold a web view may have `clip_rounded` or
`clip_corners`. While the scroller cuts through such a clip, Rune draws all that is
in it into a layer of its own and hides the web view, so the message goes blank. Give
the card a plain clip and end it with `kisa_kit::paint::corners_over`.

## Modules and who may touch them

| Module | What |
| --- | --- |
| `lib`, `ui`, `backend`, `events`, `gate`, `windows`, `root`, `clock`, `prefs`, `scenes` | The frame |
| `data` | Shared caches and pending changes |
| `hotkeys` | Commands, bindings, layers, hints |
| `nav` | Places, history |
| `undo` | The one offer, its toast |
| `shell` | Titlebars, sidebar, footer, update button |
| `startup` | Splash, closing, login screen with its tiles |
| `rows` | What the mailbox and Scheduled lists share: where rows stand, scrolling, stepping, attachments |
| `mailbox` | List, rows, selection, bulk bar, actions on mail |
| `search` | The search bar and its results |
| `reader` | A conversation, wherever it is shown |
| `labels` | The label dialog, label menus, colours |
| `compose` | Fields, editor, attachments, drafts, stash, schedule menu, AI, the New email page |
| `reply` | The reply area in a conversation |
| `scheduled` | The Scheduled page |
| `templates` | The Templates page and the slash menu |
| `settings` | The settings dialog and its pages |
| `account_setup` | Add account and Sign in again |
| `preview` | The attachment window |

A module's state struct lives in the module. `Ui` and the windows only hold it.
Modules meet through the functions each names in its `mod.rs`, not through each
other's fields. `shell::content` and `shell::titlebar` pick the page's view and
what it puts into the titlebar.

What a page gets from the shell:

- Over the mailbox the shell draws the breadcrumb. `mailbox::titlebar` returns
  only what stands at its end, an open conversation's actions.
- Every other page's `titlebar` returns
  `shell::page_titlebar(look, "Templates", actions)`.
- `root` puts `reader::window` into `shell::conversation_window`, so the reader
  draws no strip of its own.
- `search` calls `shell::name_search(ui, query)` whenever it shows results: the
  sidebar's Search button says it.
- `shell::tip::Tip` is a tooltip that opens for the keyboard too, holds more than
  a text and closes at a press. It keeps its state in the main window, so other
  windows use `hotkeys::help`.

Two traps in Rune that the shell ran into. A key handler that answers `false`
draws nothing, whatever it changed: post the change with `ui.after`. And
`El::raise` lifts above the whole window, dialogs included; among siblings it is
`El::paint_order`.

## A module from end to end

The Scheduled page, reduced to its list: the parts of `scheduled/mod.rs` that
change. The other functions there stay as they are.

```rust
#[derive(Default)]
pub struct State {
    items: Vec<ScheduledSummary>,
    error: Option<String>,
    /// Counts the requests, so that an answer to an earlier one is dropped.
    request: u64,
}

/// The page is on screen.
pub(crate) fn opened(ui: &mut Ui, _tx: &mut Tx) {
    load(ui);
}

fn load(ui: &mut Ui) {
    let request = ScheduledPageRequest {
        account_ids: nav::scope(ui),
        cursor: None,
    };
    let state = &mut ui.main_mut().scheduled;
    state.request += 1;
    let number = state.request;
    ui.ask(
        MAIN,
        |service, done| service.list_scheduled_mail_page(request, done),
        move |ui, reply, _tx| {
            let state = &mut ui.main_mut().scheduled;
            if state.request != number {
                return;
            }
            match reply {
                Ok(page) => (state.items, state.error) = (page.items, None),
                Err(error) => state.error = Some(error.message().to_owned()),
            }
        },
    );
}

pub fn view(ui: &Ui, look: Look, _cx: &mut Cx<Ui>, _layer: &mut Vec<El>) -> El {
    let state = &ui.main().scheduled;
    let reload = Button::new("scheduled-reload")
        .label("Reload")
        .on_press(|ui: &mut Ui, tx: &mut Tx| {
            hotkeys::run(ui, MAIN, Command::ScheduledReload, tx);
        })
        .build(look);
    let reload = hotkeys::help(ui, reload, "Reload", Command::ScheduledReload, None);
    let rows = state.items.iter().map(|item| {
        text(item.subject.clone()).key(format!("{}/{}", item.key.account_id, item.key.draft_id))
    });
    col()
        .child(reload)
        .children(state.error.clone().map(text))
        .children(rows)
}

pub(crate) fn enabled(_ui: &Ui, command: Command) -> bool {
    command == Command::ScheduledReload
}

pub(crate) fn run(ui: &mut Ui, command: Command, _tx: &mut Tx) {
    if command == Command::ScheduledReload {
        load(ui);
    }
}
```

Its commands need no more than that: the table in `hotkeys::commands` has
`ScheduledReload` with its key, and `hotkeys` sends everything of the Scheduled
layer to this module. Its scene, in `scheduled/scenes.rs`:

```rust
pub(crate) const SCENES: &[Scene] = &[Scene::new("scheduled-list", |ui, tx| {
    nav::toggle_page(ui, Page::Scheduled, tx);
})
.scenario(Scenario::Populated)];
```

## While a conversation loads

`reader::skeleton` stands in for it: first for the whole page, until the engine
has read it, then for each message, until its web view says `Event::Drawn`. It has
the measures of what it stands for, so nothing jumps.

A web view cannot fade in, because Rune hides it in anything that fades. So the
skeleton lies over the message, opaque, and is what fades out. Both changes come
from an answer and not from a press, which is why they call `tx.animated()`: Rune
lands such changes at once otherwise. That call also lets everything new under an
`animated_changes()` fade in on Rune's default, so what must not says
`.transition(Transition::none())`.

A message slides open and shut the same way: whole, and cut off by the place it is
in (`message::fold`). One that was collapsed is off `is_expanded` at once but stays
`is_unfolded` until it has slid shut, and only then does its web view rest. Going to
a message with the keyboard opens it without sliding, because the page jumps there
and has to be long enough for that.

## Before a conversation is opened

Most openings show no skeleton at all, because `reader::ahead` has the conversation
ready. Tell it with `ahead::expect(ui, key, after)` which one the user seems about to
open: the row the pointer rests on, the one the keyboard moved to, and after "next
conversation" the one after that. When that still holds 60 ms later, it reads the
conversation from the cache and lays out the message that will be open in a web view
nobody sees. `reader::open` then takes it over and loads it as always, which is what
marks it read.

- Nobody may learn of a conversation that is only expected. It is read with
  `peek_thread`, which contacts no server and marks nothing as read, and
  `bodies::allows_images` refuses it every image from the network, a trusted
  sender's too. Those load once it is opened.
- Two are kept at most. They go when the engine changes them, with any change of the
  accounts, and when the window is hidden.
- What arrives late for a conversation, from a web view, a timer or another thread,
  goes through `ahead::within`, because the conversation may be expected, open, or
  gone by then.

## Scenes

A scene is a name and a function that brings a fresh `Ui` into a state, named
after what it shows (`inbox`, `thread`, `compose-filled`, …).
Each module lists its own in `scenes.rs`. They are how a screen is looked at without running the app:

```sh
cargo run -p kisa-ui --example kisa_ui_scenes -- \
    --snap out.png --scene inbox --size 900x670 --scale 2 --theme dark --settle
```

`--settle` does not wait for a fade. For a conversation that has loaded, use
`--frames 60` in its place, or the picture shows the skeleton.

`--tree` prints the boxes. Scenes use the System theme so that `--theme` decides;
the app's own default is Dark. A web view never appears in a headless picture; the
reader draws a plain stand-in of the same height there.

The function runs once the mailbox is there, and does what a user would. The
engine answers at once, but the answers run after it, so a state that needs an
answer calls `ui.settle(tx)` between steps. `Scene::prepare` holds, fails or
delays calls before the start (`fake.hold(Method::LoadThread)`), and
`ui.after` follows Rune's `--at`. A picture shows one window, so
`scenes::stand_in(ui)` draws another one in its place.

Looks are not unit tested. Tests in this crate cover only what can lose, leak or
misdirect mail: who a reply goes to, when a draft is dropped, what a send
contains, which account an action reaches. `scenes::started(Scenario::…)` gives
them a `Ui` over a fake, and `ui.settle(&mut Tx::default())` runs the answers.
