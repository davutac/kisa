//! The shortcuts page's list: which heading a command stands under, and how the list is searched.

use super::commands::{Command, OPEN_ACCOUNT, USE_ACCOUNT};
use super::keymap::Keymap;
use super::keys;
use super::layers::{Layer, Scope};
use regex::Regex;
use std::sync::LazyLock;

/// A heading of the shortcuts page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    Navigation,
    Mailbox,
    Conversation,
    NewEmail,
    Replies,
    Scheduled,
    Templates,
    Settings,
    Accounts,
}

/// In the order of the page.
pub const GROUPS: [Group; 9] = [
    Group::Navigation,
    Group::Mailbox,
    Group::Conversation,
    Group::NewEmail,
    Group::Replies,
    Group::Scheduled,
    Group::Templates,
    Group::Settings,
    Group::Accounts,
];

impl Group {
    pub fn of(command: Command) -> Self {
        if account_commands().any(|account| account == command) {
            return Self::Accounts;
        }
        match command.scope() {
            Scope::Layer(Layer::Mailbox | Layer::Search) => Self::Mailbox,
            Scope::Layer(Layer::Thread) => Self::Conversation,
            Scope::Layer(Layer::Composer) => Self::NewEmail,
            Scope::Layer(Layer::ThreadComposer) => Self::Replies,
            Scope::Layer(Layer::Scheduled) => Self::Scheduled,
            Scope::Layer(Layer::Templates) => Self::Templates,
            Scope::Layer(Layer::Settings) => Self::Settings,
            Scope::App | Scope::Always | Scope::Layer(Layer::Blocking) => Self::Navigation,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Navigation => "Navigation",
            Self::Mailbox => "Mailbox",
            Self::Conversation => "Conversation",
            Self::NewEmail => "New email",
            Self::Replies => "Replies and forwards",
            Self::Scheduled => "Scheduled",
            Self::Templates => "Templates",
            Self::Settings => "Settings",
            Self::Accounts => "Accounts",
        }
    }

    pub fn commands(self) -> Vec<Command> {
        if self == Self::Accounts {
            account_commands().collect()
        } else {
            Command::all()
                .filter(|command| Self::of(*command) == self)
                .collect()
        }
    }
}

fn account_commands() -> impl Iterator<Item = Command> {
    [
        Command::AppAddAccount,
        Command::AppPreviousAccount,
        Command::AppNextAccount,
        Command::AppOpenAllAccounts,
    ]
    .into_iter()
    .chain(OPEN_ACCOUNT)
    .chain(USE_ACCOUNT)
}

/// Which commands the page shows, besides the search.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    /// Changed by the user.
    Custom,
    /// Without any key.
    Unassigned,
    Only(Group),
}

/// Other mail clients' names for the same actions.
pub(crate) fn other_names(command: Command) -> &'static str {
    use Command as C;
    match command {
        C::AppComposeMessage => "compose write",
        C::AppOpenShortcuts => "hotkeys keybindings",
        C::AppSearchMail => "find",
        C::AppToggleSpam | C::MailboxReportSpam | C::ThreadReportSpam => "junk",
        C::AppToggleStarred => "favorites favourites",
        C::ComposerAttach => "attachments",
        C::ComposerFocusMessage => "body editor",
        C::ComposerStash => "save draft",
        C::MailboxClearSelection => "deselect",
        C::MailboxNotSpam | C::ThreadNotSpam => "not junk",
        C::MailboxOpenThread => "thread",
        C::MailboxPopout | C::ThreadPopout => "pop out popout",
        C::MailboxReload | C::ScheduledReload => "refresh retry",
        C::MailboxTrashThread | C::ThreadTrashThread => "delete",
        C::SearchAskAi => "question answer plain words natural language",
        C::ThreadClose => "back to list",
        C::ThreadSummarize => "summary tldr overview",
        C::ThreadToggleAllMessages | C::ThreadToggleMessage => "fold unfold",
        _ => "",
    }
}

/// The page's list for a search and a filter, without empty groups.
pub fn find(keymap: &Keymap, query: &str, filter: Filter) -> Vec<(Group, Vec<Command>)> {
    let query = search_form(query.trim());
    // "Account 1" is a place in the sidebar, while the key 1 is another thing.
    let words: Vec<String> = WORDS
        .find_iter(&query)
        .map(|word| in_key_order(word.as_str()))
        .collect();

    GROUPS
        .into_iter()
        .filter(|group| !matches!(filter, Filter::Only(only) if only != *group))
        .filter_map(|group| {
            let commands: Vec<Command> = group
                .commands()
                .into_iter()
                .filter(|command| {
                    shown(keymap, *command, filter) && found(keymap, group, *command, &words)
                })
                .collect();
            (!commands.is_empty()).then_some((group, commands))
        })
        .collect()
}

fn shown(keymap: &Keymap, command: Command, filter: Filter) -> bool {
    match filter {
        Filter::Custom => keymap.is_changed(command),
        Filter::Unassigned => keymap.keys(command).is_empty(),
        Filter::All | Filter::Only(_) => true,
    }
}

fn found(keymap: &Keymap, group: Group, command: Command, words: &[String]) -> bool {
    if words.is_empty() {
        return true;
    }
    let platform = keymap.platform();
    let modifier = if platform.is_mac() { "cmd" } else { "ctrl" };
    let text = format!(
        "{} {} {}",
        command.label(),
        group.label(),
        other_names(command)
    )
    .to_lowercase();
    let bindings = keymap.keys(command);
    let keys: Vec<String> = bindings
        .iter()
        .flat_map(|binding| {
            [
                (*binding).to_owned(),
                binding.replacen("Mod", modifier, 1),
                keys::format(binding, platform),
            ]
        })
        .map(|key| in_key_order(&search_form(&key)))
        .collect();

    words.iter().all(|word| match word.as_str() {
        "custom" => keymap.is_changed(command),
        "default" => !keymap.is_changed(command),
        "unassigned" => bindings.is_empty(),
        // A key on its own means that very press: S finds Star, not Shift+S.
        word if word.chars().count() == 1 || word.contains('+') => {
            keys.iter().any(|key| key == word)
        }
        word => text.contains(word) || keys.iter().any(|key| key.contains(word)),
    })
}

#[expect(clippy::unwrap_used, reason = "the patterns are constants")]
fn pattern(source: &str) -> Regex {
    Regex::new(source).unwrap()
}

static WORDS: LazyLock<Regex> = LazyLock::new(|| pattern(r"account \d+|\S+"));
static REPLACEMENTS: LazyLock<[(Regex, &str); 13]> = LazyLock::new(|| {
    [
        (pattern(r"(?-u:\b)(?:command|meta)(?-u:\b)"), "cmd"),
        (pattern(r"(?-u:\b)control(?-u:\b)"), "ctrl"),
        (pattern(r"(?-u:\b)option(?-u:\b)"), "alt"),
        (pattern("⌘"), "cmd+"),
        (pattern("⌥"), "alt+"),
        (pattern("⌃"), "ctrl+"),
        (pattern("⇧"), "shift+"),
        (pattern(r"(?-u:\b)return(?-u:\b)"), "enter"),
        (pattern(r"(?-u:\b)escape(?-u:\b)"), "esc"),
        (
            pattern(r"(?-u:\b)arrow\s*(up|down|left|right)(?-u:\b)"),
            "$1",
        ),
        (pattern(r"\s+"), " "),
        (pattern(r" ?\+ ?"), "+"),
        (
            // Followed by something: "cmd k" is a press, a lone "cmd" is not.
            pattern(r"(?-u:\b)(cmd|ctrl|shift|alt|mod) (\S)"),
            "$1+$2",
        ),
    ]
});

/// One spelling for every way to name a key.
fn search_form(text: &str) -> String {
    let mut form = text.to_lowercase();
    for (pattern, replacement) in REPLACEMENTS.iter() {
        // Twice for "ctrl shift k": one match takes the first letter of the next modifier.
        for _ in 0..2 {
            form = pattern.replace_all(&form, *replacement).into_owned();
            if *replacement != "$1+$2" {
                break;
            }
        }
    }
    form
}

/// The modifiers of a press in one order, whichever way they were typed.
fn in_key_order(word: &str) -> String {
    let mut parts: Vec<&str> = word.split('+').collect();
    if parts.len() < 3 {
        return word.to_owned();
    }
    let last = parts.len() - 1;
    parts[..last].sort_unstable();
    parts.join("+")
}
