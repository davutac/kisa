//! What the operating system's notifications say, and what clicking them does.

mod icon;
mod text;

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kisa_contracts::{
    AccountId, Done, EventSink, KisaEvent, Mailbox, MailboxPlace, NotificationActivation,
    NotificationChoice, NotificationListener, NotificationPort, NotificationTarget, OsNotification,
    OutcomeIntent, OutcomeKind, Reply, ScheduledKey, SenderBrand, ShellPort, ThreadKey,
    ThreadListChange, WindowId,
};
use kisa_db::Db;
use kisa_engine::Engine;
use kisa_engine::ports::{BrandQuery, Notifier, SenderBrands};
use kisa_mail::Fut;
use kisa_send::scheduled::OutcomePresenter;
use kisa_shared::places::is_listed_in;
use kisa_store::reads::{NotificationMessage, read_message_headers};
use tokio::runtime::Handle;
use tokio::sync::oneshot;

use icon::Icons;

/// More than this many would only bury each other, so the oldest is taken down.
const MAX_SHOWN: usize = 50;
/// How many activations are remembered, since a system may report a button and a click for one.
const MAX_REMEMBERED: usize = 50;

pub struct NotificationsParts {
    pub events: Arc<dyn EventSink>,
    pub port: Arc<dyn NotificationPort>,
    /// Where what a click asks for runs.
    pub runtime: Handle,
    pub shell: Arc<dyn ShellPort>,
}

/// New mail, one-time codes and scheduled email, as the operating system shows them.
#[derive(Clone)]
pub struct Notifications(Arc<Inner>);

struct Inner {
    icons: Icons,
    parts: NotificationsParts,
    state: Mutex<State>,
}

/// What there is once the database is open.
#[derive(Clone)]
pub struct NotificationsMail {
    pub brands: Arc<dyn SenderBrands>,
    pub db: Db,
    pub engine: Engine,
}

#[derive(Default)]
struct State {
    /// Until this is set, what the user clicked waits.
    mail: Option<NotificationsMail>,
    waiting: Vec<NotificationActivation>,
    /// Oldest first.
    shown: VecDeque<Shown>,
    activated: VecDeque<String>,
    /// The window that shows scheduled outcomes, while it says it can.
    ready: Option<WindowId>,
    /// Clicked outcomes the main window is yet to show.
    opens: Vec<(ScheduledKey, OutcomeKind)>,
}

struct Shown {
    id: String,
    about: About,
}

enum About {
    Thread(ThreadKey),
    Scheduled(AccountId),
}

impl About {
    fn account_id(&self) -> &AccountId {
        match self {
            Self::Thread(key) => &key.account_id,
            Self::Scheduled(account_id) => account_id,
        }
    }
}

impl Notifications {
    pub fn new(parts: NotificationsParts) -> Self {
        Self(Arc::new(Inner {
            icons: Icons::default(),
            parts,
            state: Mutex::default(),
        }))
    }

    /// Lets notifications change mail, and does what was clicked before this.
    pub fn attach(&self, mail: NotificationsMail) {
        let waiting = {
            let mut state = self.state();
            state.mail = Some(mail);
            std::mem::take(&mut state.waiting)
        };

        for activation in waiting {
            self.activated(activation);
        }
    }

    /// The window can show scheduled outcomes now, or no longer.
    pub fn set_ready(&self, window: WindowId, is_ready: bool) {
        let opens = {
            let mut state = self.state();

            if is_ready {
                state.ready = Some(window);
                std::mem::take(&mut state.opens)
            } else {
                state.ready.take_if(|ready| *ready == window);
                Vec::new()
            }
        };

        for (key, kind) in opens {
            self.tell_window(key, kind, OutcomeIntent::Open);
        }
    }

    /// Takes down everything about an account.
    pub fn close_account(&self, account_id: &AccountId) {
        self.close_where(|about| about.account_id() == account_id);
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn close_where(&self, is_over: impl Fn(&About) -> bool) {
        let mut closed = Vec::new();
        self.state().shown.retain(|shown| {
            let is_over = is_over(&shown.about);

            if is_over {
                closed.push(shown.id.clone());
            }

            !is_over
        });

        if !closed.is_empty() {
            self.0.parts.port.close(&closed);
        }
    }

    /// Whether the system took it.
    fn show_one(&self, notification: OsNotification, about: About) -> bool {
        let id = notification.id.clone();

        let buried = {
            let mut state = self.state();
            state.shown.retain(|shown| shown.id != id);
            state.activated.retain(|activated| *activated != id);
            state.shown.push_back(Shown {
                id: id.clone(),
                about,
            });
            let is_mail = |shown: &Shown| matches!(shown.about, About::Thread(_));

            if state.shown.iter().filter(|shown| is_mail(shown)).count() > MAX_SHOWN {
                state
                    .shown
                    .iter()
                    .position(is_mail)
                    .and_then(|oldest| state.shown.remove(oldest))
            } else {
                None
            }
        };

        if let Some(buried) = buried {
            self.0.parts.port.close(&[buried.id]);
        }

        let was_shown = self.0.parts.port.show(notification);

        if !was_shown {
            self.state().shown.retain(|shown| shown.id != id);
        }

        was_shown
    }

    /// A logo only from the cache, checked against the message's own authentication: a
    /// notification never contacts the sender.
    async fn icon(&self, message: &NotificationMessage) -> Option<Arc<[u8]>> {
        let mail = self.state().mail.clone()?;
        let headers = read_message_headers(&mail.db, &message.account_id, &message.message_id)
            .await
            .ok()?;
        let SenderBrand { image_data_url, .. } = mail
            .brands
            .find(BrandQuery {
                from_address: &message.from_address,
                headers: &headers,
                allow_discovery: false,
            })
            .await?;

        self.0.icons.of(image_data_url).await
    }

    fn tell_window(&self, key: ScheduledKey, kind: OutcomeKind, intent: OutcomeIntent) {
        self.0
            .parts
            .events
            .send(KisaEvent::ScheduledOutcome { key, intent, kind });
    }

    async fn open_thread(&self, key: ThreadKey) {
        let shell = &self.0.parts.shell;

        if !matches!(
            answer(|done| shell.open_thread_window(key, done)).await,
            Some(Ok(()))
        ) {
            shell.focus_main_window();
        }
    }

    async fn act(&self, engine: Engine, choice: NotificationChoice, target: NotificationTarget) {
        let (key, has_code) = match target {
            NotificationTarget::Thread(key) => (key, false),
            NotificationTarget::OneTimeCode(key) => (key, true),
            NotificationTarget::Scheduled { key, kind } => return self.open_scheduled(key, kind),
        };

        let changed = match choice {
            NotificationChoice::Click if has_code => {
                if engine.copy_one_time_code(&key).await.is_err() {
                    self.0.parts.port.show(text::copy_failed());

                    return;
                }

                engine.set_thread_read(&key, true).await
            }
            NotificationChoice::Click | NotificationChoice::Open => {
                return self.open_thread(key).await;
            }
            NotificationChoice::MarkAsRead => engine.set_thread_read(&key, true).await,
            NotificationChoice::Trash => engine.trash_thread(&key).await,
        };

        if let Err(error) = changed {
            tracing::warn!(%error, "a notification's action failed");
        }
    }

    fn open_scheduled(&self, key: ScheduledKey, kind: OutcomeKind) {
        let open = (key, kind);
        let is_ready = {
            let mut state = self.state();
            let is_ready = state.ready.is_some();

            if !is_ready && !state.opens.contains(&open) {
                state.opens.push(open.clone());
            }

            is_ready
        };

        // Only now: the window may say it is ready as soon as it is in front.
        self.0.parts.shell.focus_main_window();

        if is_ready {
            self.tell_window(open.0, open.1, OutcomeIntent::Open);
        }
    }
}

impl Notifier for Notifications {
    fn is_supported(&self) -> bool {
        self.0.parts.port.is_supported()
    }

    fn show<'a>(&'a self, _: &'a Engine, messages: Vec<NotificationMessage>) -> Fut<'a, ()> {
        Box::pin(async move {
            for message in messages {
                let icon = self.icon(&message).await;
                let key = ThreadKey {
                    account_id: message.account_id.clone(),
                    thread_id: message.thread_id.clone(),
                };

                self.show_one(text::new_mail(&message, icon), About::Thread(key));
            }
        })
    }

    fn lists_changed(&self, changes: &[ThreadListChange]) {
        for change in changes {
            let (account_id, thread_id) = match change {
                ThreadListChange::Remove(key) => (&key.account_id, &key.thread_id),
                // The Inbox lists nothing that is in Spam or Trash.
                ThreadListChange::Upsert(thread)
                    if !thread.is_unread
                        || !is_listed_in(&thread.places, &MailboxPlace::System(Mailbox::Inbox)) =>
                {
                    (&thread.account_id, &thread.thread_id)
                }
                ThreadListChange::Upsert(_) => continue,
            };

            self.close_where(|about| {
                matches!(about, About::Thread(key)
                    if key.account_id == *account_id && key.thread_id == *thread_id)
            });
        }
    }
}

impl OutcomePresenter for Notifications {
    fn present(&self, key: &ScheduledKey, kind: OutcomeKind) -> bool {
        let is_ready = self.state().ready.is_some();

        if is_ready && self.0.parts.shell.is_main_window_visible() {
            self.tell_window(key.clone(), kind, OutcomeIntent::Feedback);

            return true;
        }

        self.0.parts.port.is_supported()
            && self.show_one(
                text::scheduled(key, kind),
                About::Scheduled(key.account_id.clone()),
            )
    }
}

impl NotificationListener for Notifications {
    fn activated(&self, activation: NotificationActivation) {
        let engine = {
            let mut state = self.state();
            let Some(NotificationsMail { engine, .. }) = state.mail.clone() else {
                state.waiting.push(activation);
                return;
            };

            state.shown.retain(|shown| shown.id != activation.id);

            if state.activated.contains(&activation.id) {
                return;
            }

            state.activated.push_back(activation.id);

            if state.activated.len() > MAX_REMEMBERED {
                state.activated.pop_front();
            }

            engine
        };

        match activation.target {
            Some(target) => {
                let this = self.clone();
                self.0.parts.runtime.spawn(async move {
                    this.act(engine, activation.choice, target).await;
                });
            }
            None => self.0.parts.shell.focus_main_window(),
        }
    }
}

/// Waits for what a shell call answers. `None` when it never does.
pub(crate) async fn answer<T: Send + 'static>(ask: impl FnOnce(Done<T>)) -> Option<Reply<T>> {
    let (sender, receiver) = oneshot::channel();
    ask(Box::new(move |reply| {
        // The one who asked may have stopped waiting.
        let _ = sender.send(reply);
    }));

    receiver.await.ok()
}
