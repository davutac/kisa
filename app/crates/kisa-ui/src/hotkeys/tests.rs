use super::*;
use crate::scenes::started;
use kisa_fake::Scenario;

/// A shortcut that heard them would archive or trash mail while somebody writes.
#[test]
fn letters_typed_into_a_field_never_run_a_command() {
    let (mut ui, _fake) = started(Scenario::Reference);
    let tx = &mut Tx::default();
    let event = KeyEvent {
        key: Key::Text("e".to_owned()),
        mods: Mods::default(),
    };
    for command in Command::all() {
        ui.keymap = Keymap::default();
        ui.keymap.assign(command, vec!["E".to_owned()]);
        assert!(!press(&mut ui, MAIN, &event, true, tx));
    }
}

/// The editor would take ⌘↩ for a line break in the message.
#[test]
fn a_send_that_cannot_run_yet_leaves_the_message_alone() {
    let (mut ui, _fake) = started(Scenario::Reference);
    let tx = &mut Tx::default();
    nav::toggle_page(&mut ui, Page::Compose, tx);
    ui.settle(tx);
    let event = KeyEvent {
        key: Key::Enter,
        mods: Mods {
            cmd: true,
            ..Mods::default()
        },
    };
    assert_eq!(nav::page(&ui), Page::Compose);
    assert!(press(&mut ui, MAIN, &event, true, tx));
}
