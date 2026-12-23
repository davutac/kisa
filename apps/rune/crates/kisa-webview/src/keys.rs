//! Which keys stay in a focused message and which go on to Kisa's shortcuts.

/// What has the keyboard inside the page, as the page's setup script reports it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PageFocus {
    #[default]
    Text,
    Link,
    /// A control the sender placed, or editable text.
    Control,
}

impl PageFocus {
    pub fn parse(name: &str) -> Self {
        match name {
            "text" => Self::Text,
            "link" => Self::Link,
            _ => Self::Control,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Key {
    pub code: u16,
    pub command: bool,
    pub control: bool,
    pub shift: bool,
}

const RETURN: u16 = 0x24;
const TAB: u16 = 0x30;
const KEYPAD_ENTER: u16 = 0x4c;
/// Left, right, down and up.
const ARROWS: std::ops::RangeInclusive<u16> = 0x7b..=0x7e;

pub(crate) fn stays_in_page(key: Key, focus: PageFocus, has_selection: bool) -> bool {
    if focus == PageFocus::Control {
        return true;
    }

    if key.command || key.control {
        return false;
    }

    match key.code {
        TAB => true,
        RETURN | KEYPAD_ENTER => focus == PageFocus::Link,
        code if ARROWS.contains(&code) => key.shift && has_selection,
        _ => false,
    }
}
