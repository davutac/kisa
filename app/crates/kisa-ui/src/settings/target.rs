//! What a search can lead to: a row of a page, which then takes the focus and stays lit until the
//! focus leaves it.

use super::{Page, SCROLLER, state};
use crate::hotkeys::Command;
use crate::ui::Ui;
use rune::{El, Tx};

/// One setting of a page. An account's page has the same ones for every account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Setting {
    Theme,
    Animations,
    LaunchAtLogin,
    RunInBackground,
    Updates,
    ThreadWindows,
    UndoSend,
    Shortcut(Command),
    Provider,
    MayReadMailbox,
    SummaryInstructions,
    LearnStyles,
    NewStyle,
    ReplyInstructions,
    CleanupInstructions,
    ImportDatabase,
    RecoveryKey,
    InlineImages,
    Name,
    Signature,
    Notifications,
    Categorization,
    Labels,
    SystemLabels,
    MailSync,
    Disconnect,
}

impl Setting {
    pub(super) fn key(self) -> String {
        match self {
            Self::Shortcut(command) => format!("shortcut-{}", command.id()),
            setting => format!("setting-{setting:?}"),
        }
    }
}

pub(crate) fn is_lit(ui: &Ui, setting: Setting) -> bool {
    ui.main().settings.view.found == Some(setting)
}

/// Goes to a setting of the page on screen. A page that loads first shows it later: the focus waits
/// for it.
pub(super) fn go_to(ui: &mut Ui, page: &Page, setting: Setting, tx: &mut Tx) {
    debug_assert_eq!(&ui.main().settings.page, page);
    state(ui).view.found = Some(setting);
    let key = setting.key();
    if let Setting::Shortcut(_) = setting {
        // A row there is a button already.
        tx.scroll_center_in(SCROLLER, key.clone());
    }
    tx.focus_when_shown(key, false);
}

/// Makes a row one that a search can lead to.
pub(crate) fn findable(ui: &Ui, setting: Setting, row: El) -> El {
    let key = setting.key();
    let row = row.key(key.clone());
    if !is_lit(ui, setting) {
        return row;
    }
    row.focusable(true).no_focus_ring().on_focus_change(
        move |ui: &mut Ui, has_focus: bool, tx: &mut Tx| {
            reached(ui, setting, &key, has_focus, tx);
        },
    )
}

pub(crate) fn reached(ui: &mut Ui, setting: Setting, key: &str, has_focus: bool, tx: &mut Tx) {
    if has_focus {
        tx.scroll_center_in(SCROLLER, key.to_owned());
    } else if state(ui).view.found == Some(setting) {
        state(ui).view.found = None;
    }
}
