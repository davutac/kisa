//! Shortcuts as text, "Mod+Shift+K": what a key press matches, how a shortcut is printed, and
//! which ones the user may choose.
//!
//! The stored form and every rule are the TypeScript app's, so a shortcut somebody recorded there
//! still means the same key here.

use super::commands::Command;
use super::layers::{Layer, Scope};
use rune::{Key, KeyEvent, PhysicalKeyCode, Tx};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Platform {
    Mac,
    Windows,
    Linux,
}

impl Platform {
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::Mac
        } else if cfg!(target_os = "windows") {
            Self::Windows
        } else {
            Self::Linux
        }
    }

    pub fn is_mac(self) -> bool {
        self == Self::Mac
    }

    /// The key `Mod` stands for.
    fn modifier(self) -> &'static str {
        if self.is_mac() { "Meta" } else { "Control" }
    }
}

/// The key and the modifiers of a stored shortcut.
fn split(binding: &str) -> (&str, Vec<&str>) {
    let mut parts: Vec<&str> = binding.split('+').collect();
    let key = parts.pop().unwrap_or_default();
    (key, parts)
}

const NAMED: [&str; 15] = [
    "ArrowDown",
    "ArrowLeft",
    "ArrowRight",
    "ArrowUp",
    "Backspace",
    "Delete",
    "End",
    "Enter",
    "Escape",
    "Home",
    "Insert",
    "PageDown",
    "PageUp",
    "Space",
    "Tab",
];
const MODIFIERS: [&str; 4] = ["Mod", "Control", "Alt", "Shift"];
const PUNCTUATION: &str = "-=[]\\;',./`";
const SHIFTED: &str = "!@#$%^&*()_+{}|:\"<>?~";

/// What Shift makes of a digit or a punctuation key on a US keyboard.
fn shifted(key: &str) -> Option<char> {
    let mut chars = key.chars();
    let (Some(key), None) = (chars.next(), chars.next()) else {
        return None;
    };
    "1234567890-=[]\\;',./`"
        .chars()
        .position(|plain| plain == key)
        .and_then(|place| SHIFTED.chars().nth(place))
}

fn single(key: &str) -> Option<char> {
    let mut chars = key.chars();
    match (chars.next(), chars.next()) {
        (Some(only), None) => Some(only),
        _ => None,
    }
}

fn is_function_key(key: &str) -> bool {
    key.strip_prefix('F').is_some_and(|number| {
        !number.starts_with('0')
            && number
                .parse::<u8>()
                .is_ok_and(|number| (1..=24).contains(&number))
    })
}

fn is_key(key: &str) -> bool {
    NAMED.contains(&key)
        || is_function_key(key)
        || single(key).is_some_and(|key| {
            key.is_ascii_uppercase()
                || key.is_ascii_digit()
                || PUNCTUATION.contains(key)
                || SHIFTED.contains(key)
        })
}

/// One form for shortcuts that are the same press: `Shift+/` and `?`, `Mod` and the key it stands
/// for.
pub fn canonical(binding: &str, platform: Platform) -> String {
    let (key, modifiers) = split(binding);
    let symbol = if modifiers.contains(&"Shift") {
        shifted(key)
    } else {
        None
    };
    let mut parts: Vec<&str> = modifiers
        .into_iter()
        .filter(|name| *name != "Shift" || symbol.is_none())
        .map(|name| {
            if name == "Mod" {
                platform.modifier()
            } else {
                name
            }
        })
        .collect();
    parts.sort_unstable();

    let mut canonical = parts.join("+");
    if !canonical.is_empty() {
        canonical.push('+');
    }
    match symbol {
        Some(symbol) => canonical.push(symbol),
        None => canonical.push_str(key),
    }
    canonical
}

/// The shortcut as a keycap shows it: `⇧⌘K` on a Mac, `Ctrl+Shift+K` elsewhere.
pub fn format(binding: &str, platform: Platform) -> String {
    let (key, modifiers) = split(binding);
    let mut parts: Vec<&str> = modifiers
        .into_iter()
        .map(|name| {
            if name == "Mod" {
                platform.modifier()
            } else {
                name
            }
        })
        .collect();

    if !platform.is_mac() {
        parts.push(key);
        return parts
            .into_iter()
            .map(|key| match key {
                "Control" => "Ctrl",
                "Delete" => "Del",
                "Escape" => "Esc",
                "ArrowUp" => "Up",
                "ArrowDown" => "Down",
                "ArrowLeft" => "Left",
                "ArrowRight" => "Right",
                key => key,
            })
            .collect::<Vec<_>>()
            .join("+");
    }

    // The order macOS prints modifiers in.
    parts.sort_by_key(|name| {
        ["Control", "Alt", "Shift", "Meta"]
            .iter()
            .position(|known| known == name)
    });
    parts.push(key);
    parts
        .into_iter()
        .map(|key| match key {
            "Meta" => "⌘",
            "Control" => "⌃",
            "Alt" => "⌥",
            "Shift" => "⇧",
            "Backspace" => "⌫",
            "Delete" => "⌦",
            "Enter" => "↩",
            "Escape" => "⎋",
            "Tab" => "⇥",
            "Space" => "␣",
            "ArrowUp" => "↑",
            "ArrowDown" => "↓",
            "ArrowLeft" => "←",
            "ArrowRight" => "→",
            "PageUp" => "⇞",
            "PageDown" => "⇟",
            "Home" => "↖",
            "End" => "↘",
            key => key,
        })
        .collect()
}

/// A key press in the terms shortcuts are written in.
#[derive(Clone, Debug, PartialEq)]
pub struct Press {
    /// The character typed, or the name of the key.
    key: String,
    code: Option<PhysicalKeyCode>,
    meta: bool,
    control: bool,
    alt: bool,
    shift: bool,
}

impl Press {
    /// `None` for keys no shortcut can use, such as a modifier on its own.
    pub fn read(event: &KeyEvent, tx: &Tx) -> Option<Self> {
        Self::new(event, tx.physical_key(), tx.key_platform().mac())
    }

    fn new(event: &KeyEvent, code: Option<PhysicalKeyCode>, mac: bool) -> Option<Self> {
        let named = |name: &str| Some(name.to_owned());
        let key = match &event.key {
            Key::Text(text) => Some(text.clone()),
            Key::Command(typed) => Some(typed.to_string()),
            Key::Enter => named("Enter"),
            Key::Backspace => named("Backspace"),
            Key::Delete => named("Delete"),
            Key::Left => named("ArrowLeft"),
            Key::Right => named("ArrowRight"),
            Key::Up => named("ArrowUp"),
            Key::Down => named("ArrowDown"),
            Key::Home => named("Home"),
            Key::End => named("End"),
            Key::PageUp => named("PageUp"),
            Key::PageDown => named("PageDown"),
            Key::Insert => named("Insert"),
            Key::Escape => named("Escape"),
            Key::Tab => named("Tab"),
            Key::Function(number) => Some(format!("F{number}")),
            _ => None,
        }?;
        let mods = event.mods;

        Some(Self {
            key,
            code,
            meta: if mac { mods.cmd } else { mods.logo },
            control: mods.ctrl || (!mac && mods.cmd),
            alt: mods.alt,
            shift: mods.shift,
        })
    }

    /// Whether this press is `binding`.
    pub fn matches(&self, binding: &str, platform: Platform) -> bool {
        let (key, modifiers) = split(binding);

        self.matches_one(key, &modifiers, platform)
            // Shift and a digit or a symbol key also arrives as the symbol it types.
            || (modifiers.contains(&"Shift")
                && shifted(key).is_some_and(|symbol| {
                    symbol != '+' && self.matches_one(symbol.encode_utf8(&mut [0; 4]), &modifiers, platform)
                }))
    }

    fn matches_one(&self, key: &str, modifiers: &[&str], platform: Platform) -> bool {
        let has = |name: &str| {
            modifiers.contains(&name) || (platform.modifier() == name && modifiers.contains(&"Mod"))
        };
        let (shift, alt) = (has("Shift"), has("Alt"));
        let symbol =
            !shift && single(key).is_some_and(|key| !key.is_ascii_digit() && !key.is_alphabetic());
        let typed = self.typed(key);

        (typed || ((shift || alt) && self.is_punctuation(key)))
            && self.meta == has("Meta")
            && self.control == has("Control")
            && self.alt == alt
            // A symbol may need Shift on this keyboard; the character is what counts.
            && ((typed && symbol) || self.shift == shift)
    }

    fn typed(&self, key: &str) -> bool {
        if key == "Space" {
            return self.key == " ";
        }
        if self.key.eq_ignore_ascii_case(key) {
            return true;
        }
        // Option, dead keys and other alphabets hide the letter, but not where the key sits.
        single(key).is_some_and(|key| {
            (key.is_ascii_uppercase() || key.is_ascii_digit())
                && !single(&self.key).is_some_and(|typed| typed.is_ascii_alphanumeric())
                && self.code.and_then(letter_or_digit) == Some(key)
        })
    }

    fn is_punctuation(&self, key: &str) -> bool {
        let Some(key) = single(key).filter(|key| PUNCTUATION.contains(*key)) else {
            return false;
        };
        self.code.and_then(punctuation) == Some(key)
            && match single(&self.key) {
                Some(typed) if typed.is_ascii_graphic() => {
                    shifted(key.encode_utf8(&mut [0; 4])) == Some(typed)
                }
                _ => true,
            }
    }
}

fn letter_or_digit(code: PhysicalKeyCode) -> Option<char> {
    use PhysicalKeyCode as K;
    let letters = [
        K::KeyA,
        K::KeyB,
        K::KeyC,
        K::KeyD,
        K::KeyE,
        K::KeyF,
        K::KeyG,
        K::KeyH,
        K::KeyI,
        K::KeyJ,
        K::KeyK,
        K::KeyL,
        K::KeyM,
        K::KeyN,
        K::KeyO,
        K::KeyP,
        K::KeyQ,
        K::KeyR,
        K::KeyS,
        K::KeyT,
        K::KeyU,
        K::KeyV,
        K::KeyW,
        K::KeyX,
        K::KeyY,
        K::KeyZ,
    ];
    let digits = [
        K::Digit0,
        K::Digit1,
        K::Digit2,
        K::Digit3,
        K::Digit4,
        K::Digit5,
        K::Digit6,
        K::Digit7,
        K::Digit8,
        K::Digit9,
    ];
    ('A'..='Z')
        .zip(letters)
        .chain(('0'..='9').zip(digits))
        .find_map(|(character, key)| (key == code).then_some(character))
}

fn punctuation(code: PhysicalKeyCode) -> Option<char> {
    use PhysicalKeyCode as K;
    Some(match code {
        K::Comma => ',',
        K::Period => '.',
        K::Slash => '/',
        K::Semicolon => ';',
        K::Quote => '\'',
        K::BracketLeft => '[',
        K::BracketRight => ']',
        K::Minus => '-',
        K::Equal => '=',
        K::Backquote => '`',
        K::Backslash => '\\',
        _ => return None,
    })
}

/// Whether `binding` runs `command` while a text field has the keyboard. A plain key such as C for
/// New email must never eat a letter somebody types.
pub fn works_in_text(command: Command, binding: &str) -> bool {
    command.in_text()
        && (binding == "Escape" || binding.starts_with("Mod+") || binding.starts_with("Control+"))
}

const RESERVED: [&str; 28] = [
    "Mod+A",
    "Mod+C",
    "Mod+X",
    "Mod+V",
    "Mod+Shift+V",
    "Mod+Alt+Shift+V",
    "Mod+Y",
    "Mod+Shift+Z",
    "Mod+Q",
    "Mod+W",
    "Mod+Shift+W",
    "Mod+M",
    "Mod+H",
    "Mod+0",
    "Mod+-",
    "Mod+=",
    "Mod+Shift+=",
    "Mod+Shift+I",
    "Mod+Alt+I",
    "Mod+Alt+H",
    "Mod+Control+F",
    "F11",
    "F12",
    "Alt+F4",
    "Alt+Tab",
    "Mod+Space",
    "Mod+Tab",
    "Mod+Shift+Tab",
];

/// What the message editor does with the keyboard. Shift+7 and Shift+8 also arrive as the symbols
/// they type.
const EDITING: [&str; 18] = [
    "Mod+B",
    "Mod+E",
    "Mod+I",
    "Mod+U",
    "Mod+Z",
    "Mod+Alt+0",
    "Mod+Alt+C",
    "Mod+Shift+7",
    "Mod+Shift+8",
    "Mod+&",
    "Mod+*",
    "Mod+Shift+B",
    "Mod+Shift+S",
    "Mod+Shift+U",
    "Control+A",
    "Control+D",
    "Control+E",
    "Control+H",
];

fn modifiers_in_order(binding: &str, mac: bool) -> bool {
    let (key, modifiers) = split(binding);
    let mut ordered: Vec<&str> = MODIFIERS
        .into_iter()
        .filter(|name| modifiers.contains(name))
        .collect();
    ordered.push(key);

    (mac || !modifiers.contains(&"Control"))
        && !(modifiers.contains(&"Shift") && single(key).is_some_and(|key| SHIFTED.contains(key)))
        && ordered.join("+") == binding
}

/// Why `binding` cannot be a shortcut for `command`, in words for the user. Stored shortcuts pass
/// the same check as newly recorded ones.
pub fn problem(command: Command, binding: &str, platform: Platform) -> Option<&'static str> {
    let (key, modifiers) = split(binding);
    let mac = platform.is_mac();

    if !is_key(key) || !modifiers_in_order(binding, mac) {
        return Some("That key isn’t supported. Try another shortcut.");
    }
    if command.default_keys(platform).contains(&binding) {
        return None;
    }
    if matches!(key, "Tab" | "Escape" | "F6") || RESERVED.contains(&binding) {
        return Some("That shortcut is reserved for navigation or editing.");
    }
    if !mac && modifiers.contains(&"Alt") && modifiers.contains(&"Mod") {
        return Some("Ctrl+Alt is reserved for typing with AltGr.");
    }

    let in_text = works_in_text(command, binding);

    if matches!(
        command.scope(),
        Scope::Layer(Layer::Composer | Layer::ThreadComposer)
    ) && !in_text
    {
        return Some(if mac {
            "Include Command or Control while composing."
        } else {
            "Include Ctrl while composing."
        });
    }
    if in_text
        && (EDITING.contains(&binding)
            || key.starts_with("Arrow")
            || matches!(
                key,
                "Backspace" | "Delete" | "Home" | "End" | "PageUp" | "PageDown"
            ))
    {
        return Some("That shortcut is used to edit text.");
    }

    None
}

/// What pressing a key while recording a shortcut gives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Recorded {
    /// Not a press to record: a repeat, or a modifier so far.
    Waiting,
    Unsupported,
    Binding(String),
}

/// Reads a shortcut from the key the user pressed to record one.
pub fn record(event: &KeyEvent, tx: &Tx) -> Recorded {
    if tx.key_repeat() || matches!(event.key, Key::Modifier { .. } | Key::CapsLock) {
        return Recorded::Waiting;
    }
    let platform = Platform::current();
    let mac = platform.is_mac();
    let Some(press) = Press::read(event, tx) else {
        return Recorded::Unsupported;
    };

    let mut parts = Vec::new();
    if if mac { press.meta } else { press.control } {
        parts.push("Mod");
    }
    if mac && press.control {
        parts.push("Control");
    }
    if press.alt {
        parts.push("Alt");
    }

    let upper = press.key.to_uppercase();
    let mut key = if press.key == " " {
        "Space".to_owned()
    } else if single(&press.key).is_some() && is_key(&upper) {
        upper
    } else if let Some(character) = press.code.and_then(letter_or_digit) {
        character.to_string()
    } else {
        press.key.clone()
    };

    // A symbol is stored as the character typed, even where this keyboard needs Shift for it.
    // A plus is what separates the parts, so it is stored as the key it shares.
    if press.shift && key == "+" {
        parts.push("Shift");
        key = "=".into();
    } else if press.shift
        && !single(&key).is_some_and(|key| PUNCTUATION.contains(key) || SHIFTED.contains(key))
    {
        parts.push("Shift");
    }
    parts.push(&key);
    let binding = parts.join("+");

    if is_key(&key) && press.matches(&binding, platform) {
        Recorded::Binding(binding)
    } else {
        Recorded::Unsupported
    }
}
