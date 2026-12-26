//! The search over the tabs: every page and setting by its name, its page's name and some words that
//! mean the same.

use super::{Page, target::Setting};
use crate::hotkeys::groups::{GROUPS, other_names};
use crate::ui::Ui;
use kisa_contracts::AccountProvider;

pub(super) struct Item {
    pub page: Page,
    /// `None` is the page itself.
    pub setting: Option<Setting>,
    pub title: String,
    /// The name of a shortcut's group.
    pub group: Option<&'static str>,
    terms: String,
}

impl Item {
    pub fn id(&self) -> String {
        match self.setting {
            Some(setting) => format!("{}/{}", self.page.id(), setting.key()),
            None => self.page.id(),
        }
    }
}

type Row = (Setting, &'static str, &'static str);

// Each list follows its page's order, which is the order results keep when they match equally well.

const GENERAL: [Row; 7] = [
    (
        Setting::Theme,
        "Theme",
        "appearance dark light mode color scheme system",
    ),
    (
        Setting::Animations,
        "Animations",
        "appearance motion transitions reduce lag",
    ),
    (
        Setting::LaunchAtLogin,
        "Launch at login",
        "system startup start automatically",
    ),
    (
        Setting::RunInBackground,
        "Run in background",
        "system tray menu bar keep running close window notifications",
    ),
    (
        Setting::Updates,
        "Updates",
        "system check version download install upgrade",
    ),
    (
        Setting::ThreadWindows,
        "Always open threads in new windows",
        "conversations pop out separate",
    ),
    (
        Setting::UndoSend,
        "Undo send",
        "sending delay cancel take back recall unsend mistake",
    ),
];

const AI: [Row; 3] = [
    (
        Setting::Provider,
        "AI provider",
        "claude codex opencode model reasoning variant cli subscription",
    ),
    (
        Setting::MayReadMailbox,
        "Let AI read your mail",
        "ask ai questions mailbox search consent privacy allow",
    ),
    (
        Setting::SummaryInstructions,
        "Summary instructions",
        "prompt summarize summaries conversation thread length language",
    ),
];

const WRITING: [Row; 4] = [
    (
        Setting::LearnStyles,
        "Make AI sound like you",
        "learn analyze sent emails",
    ),
    (Setting::NewStyle, "Add a style", "new create template"),
    (
        Setting::ReplyInstructions,
        "Reply instructions",
        "prompt generate write replies",
    ),
    (
        Setting::CleanupInstructions,
        "Draft cleanup instructions",
        "prompt clean improve draft",
    ),
];

const DATA: [Row; 3] = [
    (
        Setting::ImportDatabase,
        "Import database",
        "restore backup migrate",
    ),
    (
        Setting::RecoveryKey,
        "Recovery key",
        "export encryption backup",
    ),
    (
        Setting::InlineImages,
        "Keep images from opened emails",
        "cache storage retention pictures delete",
    ),
];

const ACCOUNT: [Row; 8] = [
    (
        Setting::Name,
        "Sender name",
        "mail display from rename sender",
    ),
    (
        Setting::Signature,
        "Email signature",
        "mail sign-off footer",
    ),
    (
        Setting::Notifications,
        "New email notifications",
        "mail alerts notify",
    ),
    (
        Setting::Categorization,
        "Automatic categorization",
        "mail ai labels sort classify automatic",
    ),
    (
        Setting::Labels,
        "Labels",
        "create rename delete sync folders",
    ),
    (
        Setting::SystemLabels,
        "System labels",
        "labels inbox sent important",
    ),
    (
        Setting::MailSync,
        "Mail sync",
        "sync now reindex index sign in again password",
    ),
    (
        Setting::Disconnect,
        "Disconnect",
        "remove sign out delete account",
    ),
];

/// Everything a search can find, in the order the dialog shows it.
fn items(ui: &Ui) -> Vec<Item> {
    let has_login_item = ui.service().launch_at_login_supported();
    let mut items = Vec::new();
    let mut add = |page: Page, own_terms: &str, rows: &[Row]| {
        items.push(Item {
            title: page.label().to_owned(),
            terms: own_terms.to_owned(),
            page: page.clone(),
            setting: None,
            group: None,
        });
        // A setting is found by its page's keywords too, so an account's display name finds that
        // account's settings.
        items.extend(
            rows.iter()
                .filter(|(setting, ..)| match setting {
                    Setting::LaunchAtLogin => has_login_item,
                    Setting::LearnStyles => ui.data.writing_styles.has_generic(),
                    _ => true,
                })
                .map(|(setting, title, terms)| Item {
                    title: (*title).to_owned(),
                    terms: format!("{terms} {own_terms}"),
                    page: page.clone(),
                    setting: Some(*setting),
                    group: None,
                }),
        );
    };
    add(Page::General, "", &GENERAL);
    let shortcuts = "keyboard hotkeys keybindings keys customize reset";
    add(Page::Shortcuts, shortcuts, &[]);
    add(Page::Ai, "", &AI);
    let own_terms = "ai style tone voice professional friendly casual direct";
    add(Page::Writing, own_terms, &WRITING);
    add(Page::Data, "", &DATA);
    for account in ui.data.accounts.all() {
        let terms = format!(
            "account {} {}",
            account.display_name.as_deref().unwrap_or_default(),
            provider_word(account.provider),
        );
        add(Page::Account(account.account_id.clone()), &terms, &ACCOUNT);
    }

    let commands = GROUPS.into_iter().flat_map(|group| {
        group.commands().into_iter().map(move |command| Item {
            title: command.label().to_owned(),
            terms: format!("{} {} {shortcuts}", group.label(), other_names(command)),
            page: Page::Shortcuts,
            setting: Some(Setting::Shortcut(command)),
            group: Some(group.label()),
        })
    });
    let after_shortcuts = items
        .iter()
        .position(|item| item.page == Page::Ai)
        .unwrap_or(items.len());
    items.splice(after_shortcuts..after_shortcuts, commands);
    items
}

fn provider_word(provider: AccountProvider) -> &'static str {
    match provider {
        AccountProvider::Gmail => "gmail",
        AccountProvider::Icloud => "icloud",
        AccountProvider::Imap => "imap",
        AccountProvider::Outlook => "outlook",
    }
}

/// The items whose title, page name and keywords hold every word typed. A title that is the query,
/// then one that starts with it, then one that holds every word, rank first; ties keep the dialog's
/// order.
pub(super) fn find(ui: &Ui, query: &str) -> Vec<Item> {
    let query = query.to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    if words.is_empty() {
        return Vec::new();
    }
    let phrase = words.join(" ");
    let mut found: Vec<(u8, Item)> = items(ui)
        .into_iter()
        .filter_map(|item| {
            let title = item.title.to_lowercase();
            let text = format!("{title} {} {}", item.page.label(), item.terms).to_lowercase();
            if !words.iter().all(|word| text.contains(word)) {
                return None;
            }
            let rank = if title == phrase {
                0
            } else if title.starts_with(&phrase) {
                1
            } else if words.iter().all(|word| title.contains(word)) {
                2
            } else {
                3
            };
            Some((rank, item))
        })
        .collect();
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().map(|(_, item)| item).collect()
}
