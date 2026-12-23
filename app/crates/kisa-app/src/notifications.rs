//! The system's notifications. It keeps them while Kisa is not running, so what one is about
//! travels with it as text, and is read back with suspicion.

use std::sync::Arc;

use kisa_contracts::{
    AccountId, DraftId, NotificationActivation, NotificationChoice, NotificationListener,
    NotificationPort, NotificationTarget, OsNotification, OutcomeKind, ScheduledKey, ThreadId,
    ThreadKey,
};
use rune_notify::{Click, Identity, Notification, NotificationImage};

const ABOUT: &str = "about";
const ACCOUNT: &str = "account";
const ITEM: &str = "item";

const THREAD: &str = "thread";
const CODE: &str = "code";
const ATTENTION: &str = "scheduled-attention";
const SENT: &str = "scheduled-sent";

pub struct SystemNotifications;

/// Tells the system whose notifications these are, which macOS reads from the bundle. Call it before
/// there is a window: Windows also groups those by it.
pub fn introduce(id: &str) {
    if let Err(error) = rune_notify::register(&Identity::new(id, "Kisa")) {
        tracing::warn!(%error, "there will be no notifications");
    }
}

/// Takes clicks on notifications an installed app left behind on Windows, which starts the app for
/// them. Call it once the app runs.
pub fn answer_for_installed_app() {
    #[cfg(windows)]
    if let Err(error) = rune_notify::serve_activations(&kisa_updates::released::toast_activator(
        crate::start::RELEASE,
    )) {
        tracing::warn!(%error, "notifications only work while the app runs");
    }
}

impl NotificationPort for SystemNotifications {
    fn is_supported(&self) -> bool {
        rune_notify::available()
    }

    fn show(&self, notification: OsNotification) -> bool {
        // Rune has no place for a subtitle, so it is the first line.
        let body = match notification.subtitle {
            Some(subtitle) if notification.body.is_empty() => subtitle,
            Some(subtitle) => format!("{subtitle}\n{}", notification.body),
            None => notification.body,
        };
        let mut shown = Notification::new(notification.id, notification.title)
            .body(body)
            .sound(!notification.silent);

        if let Some(group) = notification.group {
            shown = shown.group(group.as_str());
        }

        if let Some(icon) = notification.icon {
            shown = shown.avatar(NotificationImage::png(icon.to_vec()));
        }

        for choice in notification.buttons {
            if let Some(name) = action(choice) {
                shown = shown.action(name, choice.label());
            }
        }

        if let Some(target) = notification.target {
            let (about, account, item) = match &target {
                NotificationTarget::Thread(key) => {
                    (THREAD, &key.account_id, key.thread_id.as_str())
                }
                NotificationTarget::OneTimeCode(key) => {
                    (CODE, &key.account_id, key.thread_id.as_str())
                }
                NotificationTarget::Scheduled { key, kind } => {
                    let about = match kind {
                        OutcomeKind::Attention => ATTENTION,
                        OutcomeKind::Sent => SENT,
                    };
                    (about, &key.account_id, key.draft_id.as_str())
                }
            };
            shown = shown
                .info(ABOUT, about)
                .info(ACCOUNT, account.as_str())
                .info(ITEM, item);
        }

        rune_notify::post(&shown)
    }

    fn close(&self, ids: &[String]) {
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        rune_notify::remove(&ids);
    }
}

/// Call it before the app runs, so that the click that launched Kisa is heard.
pub fn listen(listener: Arc<dyn NotificationListener>) {
    rune_notify::on_click(move |click| listener.activated(activation(&click)));
}

fn activation(click: &Click) -> NotificationActivation {
    let choice = [
        NotificationChoice::Open,
        NotificationChoice::MarkAsRead,
        NotificationChoice::Trash,
    ]
    .into_iter()
    .find(|choice| action(*choice) == click.action())
    .unwrap_or(NotificationChoice::Click);

    NotificationActivation {
        id: click.id.clone(),
        choice,
        target: target(click),
    }
}

fn target(click: &Click) -> Option<NotificationTarget> {
    let account_id = AccountId::new(click.get(ACCOUNT)?).ok()?;
    let item = click.get(ITEM)?;
    let thread = |account_id| {
        ThreadId::new(item).ok().map(|thread_id| ThreadKey {
            account_id,
            thread_id,
        })
    };
    let scheduled = |account_id, kind| {
        DraftId::new(item)
            .ok()
            .map(|draft_id| NotificationTarget::Scheduled {
                key: ScheduledKey {
                    account_id,
                    draft_id,
                },
                kind,
            })
    };

    match click.get(ABOUT)? {
        THREAD => thread(account_id).map(NotificationTarget::Thread),
        CODE => thread(account_id).map(NotificationTarget::OneTimeCode),
        ATTENTION => scheduled(account_id, OutcomeKind::Attention),
        SENT => scheduled(account_id, OutcomeKind::Sent),
        _ => None,
    }
}

const fn action(choice: NotificationChoice) -> Option<&'static str> {
    match choice {
        NotificationChoice::Click => None,
        NotificationChoice::Open => Some("open"),
        NotificationChoice::MarkAsRead => Some("mark-as-read"),
        NotificationChoice::Trash => Some("trash"),
    }
}
