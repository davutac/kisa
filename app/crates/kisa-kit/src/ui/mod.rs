//! Kisa's components: the look of `components/ui` in the renderer over the
//! behaviour of `rune_headless`.
//!
//! A component is a builder that takes the [`Look`](crate::Look) last. What it
//! has to remember between commits (is it open, which row is lit, the text
//! being typed) is a small struct the screen keeps in its own state and names
//! with an accessor, `|s: &mut Screen| &mut s.menu`. README.md has one example
//! for each.

use rune::Tx;
use std::rc::Rc;

/// Where a component's state is kept in the screen's.
pub(crate) type Lens<S, T> = Rc<dyn Fn(&mut S) -> &mut T>;
/// What a component calls when something was chosen.
pub(crate) type Run<S> = Rc<dyn Fn(&mut S, &mut Tx)>;
/// The same, with the new value.
pub(crate) type Give<S, T> = Rc<dyn Fn(&mut S, T, &mut Tx)>;

pub mod ai;
pub mod alert;
pub mod avatar;
pub mod badge;
pub mod breadcrumb;
pub mod button;
pub mod button_group;
pub mod checkbox;
pub mod color_picker;
pub mod combobox;
pub mod command;
pub mod confirm;
pub mod date_picker;
mod date_text;
pub mod dialog;
pub mod empty;
pub mod field;
pub mod field_menu;
pub mod input;
pub mod input_group;
pub mod item;
pub mod kbd;
pub mod menu;
pub mod picks;
pub mod popover;
pub mod popup_list;
pub mod progress;
pub mod radio;
pub mod scroll_area;
pub mod select;
pub mod separator;
pub mod settings;
pub mod skeleton;
pub mod sortable;
pub mod splitter;
pub mod surface;
pub mod switch;
pub mod tabs;
pub mod time_input;
pub mod toast;
pub mod toggle;
pub mod toolbar;
pub mod trigger_menu;
