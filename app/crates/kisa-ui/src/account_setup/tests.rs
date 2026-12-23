//! What may not happen to an app password or an account: a password that stays
//! behind, shows up anywhere, or goes to a server or account it was not typed
//! for. The surface is driven as a user drives it, headless.

use super::form::{Form, Mode, Side, provider_again};
use super::{AccountSetup, Change, Presentation, SIZE, view};
use kisa_contracts::{
    AccountId, AccountProvider, AccountSetupService, Done, MicrosoftAccountSetup,
    PasswordAccountSetup, SetupTarget, SignInAgain, SignInMethod, UserError, fallback,
};
use kisa_kit::{Look, fonts, window_root};
use rune::{App, AppSpec, ColorScheme, Cx, El, Env, Key, KeyEvent, Mods, Runtime, TextEdit};
use std::sync::{Arc, Mutex};

const PASSWORD: &str = "tulip7canal";

#[derive(Default)]
struct Recorded {
    /// Address, password and servers of every password sign-in.
    sent: Vec<(String, String, bool)>,
    microsoft: Vec<String>,
    waiting: Vec<Done<()>>,
    cancelled: usize,
    closed: usize,
}

struct FakeService {
    target: SetupTarget,
    recorded: Mutex<Recorded>,
}

impl FakeService {
    fn with<T>(&self, read: impl FnOnce(&mut Recorded) -> T) -> T {
        read(
            &mut self
                .recorded
                .lock()
                .expect("no test panics while holding it"),
        )
    }

    /// Answers the oldest sign-in that waits.
    fn refuse(&self) {
        let done = self.with(|recorded| recorded.waiting.remove(0));
        done(Err(UserError::from(fallback::ACCOUNT_SETUP_SUBMIT)));
    }
}

impl AccountSetupService for FakeService {
    fn target(&self) -> SetupTarget {
        self.target.clone()
    }

    fn submit(&self, setup: PasswordAccountSetup, done: Done<()>) {
        self.with(|recorded| {
            recorded.sent.push((
                setup.email,
                setup.password.expose().to_owned(),
                setup.servers.is_some(),
            ));
            recorded.waiting.push(done);
        });
    }

    fn sign_in_with_microsoft(&self, setup: MicrosoftAccountSetup, done: Done<()>) {
        self.with(|recorded| {
            recorded.microsoft.push(setup.email);
            recorded.waiting.push(done);
        });
    }

    fn cancel_microsoft_sign_in(&self) {
        self.with(|recorded| recorded.cancelled += 1);
    }

    fn close(&self) {
        self.with(|recorded| recorded.closed += 1);
    }
}

type Posted = Arc<Mutex<Vec<Change>>>;

/// A window with nothing but the setup in it, and what a user can do to it.
struct Surface {
    runtime: Runtime<AccountSetup>,
    service: Arc<FakeService>,
    posted: Posted,
}

fn draw(setup: &AccountSetup, cx: &mut Cx<AccountSetup>) -> El {
    let look = Look::read(cx, ColorScheme::Light, true);
    let mut layer = Vec::new();
    let screen = view(
        setup,
        |setup: &mut AccountSetup| setup,
        look,
        Presentation::Sheet,
        |_: &mut AccountSetup, _| {},
        &mut layer,
    );
    window_root(cx, look, screen, layer)
}

fn setup_over(service: &Arc<FakeService>, posted: &Posted) -> AccountSetup {
    let posted = posted.clone();
    AccountSetup::new(
        service.clone(),
        Arc::new(move |change| {
            if let Ok(mut posted) = posted.lock() {
                posted.push(change);
            }
        }),
    )
}

impl Surface {
    fn open(sign_in_again: Option<SignInAgain>) -> Self {
        let service = Arc::new(FakeService {
            target: SetupTarget {
                microsoft_available: true,
                sign_in_again,
            },
            recorded: Mutex::default(),
        });
        let posted = Posted::default();
        let setup = setup_over(&service, &posted);
        let spec = AppSpec::new(
            "Add account",
            SIZE,
            || unreachable!("the state is given"),
            draw,
        );
        let mut runtime = App::new(fonts::with_fonts(spec))
            .with_state(setup)
            .headless_runtime(SIZE, Env::new(false, 2.0));
        runtime.update(|setup, tx| setup.opened(tx));
        runtime.settle_all();
        Self {
            runtime,
            service,
            posted,
        }
    }

    /// Input is delivered by the next frame; settling alone may leave it queued.
    fn settle(&mut self) {
        self.runtime.frame(1.0 / 60.0);
        self.runtime.settle_all();
    }

    fn press(&mut self, key: &str) {
        self.runtime.click(key);
        self.settle();
    }

    fn key(&mut self, key: Key, mods: Mods) {
        self.runtime.key(KeyEvent { key, mods });
        self.settle();
    }

    fn type_into(&mut self, field: &str, text: &str) {
        self.press(field);
        for character in text.chars() {
            self.key(Key::Text(character.to_string()), Mods::default());
        }
    }

    fn enter(&mut self) {
        self.key(Key::Enter, Mods::default());
    }

    /// Runs what the engine's answers left for the UI thread.
    fn receive(&mut self) {
        let changes = std::mem::take(&mut *self.posted.lock().expect("no test panics with it"));
        for change in changes {
            self.runtime.update(|setup, tx| change(setup, tx));
        }
        self.runtime.settle_all();
    }

    fn sent(&self) -> Vec<(String, String, bool)> {
        self.service.with(|recorded| recorded.sent.clone())
    }

    fn holds_password(&self) -> bool {
        self.runtime
            .state
            .password
            .expose_secret(|text| text.contains(PASSWORD))
    }
}

fn account(address: &str, method: SignInMethod) -> SignInAgain {
    SignInAgain {
        account_id: AccountId::new(address).expect("a valid address"),
        method,
    }
}

#[test]
fn the_password_is_taken_once_and_shows_up_nowhere() {
    let mut surface = Surface::open(None);
    surface.press("provider-gmail");
    surface.type_into("account-email", "mara@gmail.com");
    surface.type_into("account-password", PASSWORD);

    assert!(surface.holds_password(), "the test typed a password");
    let tree = surface.runtime.accessibility_json().to_string();
    assert!(tree.contains("mara@gmail.com"), "the tree lists the fields");
    assert!(!tree.contains(PASSWORD));
    assert!(!format!("{:?}", surface.runtime.state.password).contains(PASSWORD));

    surface.enter();
    let once = vec![("mara@gmail.com".to_owned(), PASSWORD.to_owned(), false)];
    assert_eq!(surface.sent(), once);
    assert!(!surface.holds_password(), "sending wipes the field");

    // Neither the dots that are left nor a second Return send anything.
    surface.enter();
    assert_eq!(surface.sent(), once);

    surface.service.refuse();
    surface.receive();
    assert!(surface.runtime.state.password.is_empty());
    let undo = Mods {
        cmd: true,
        ..Mods::default()
    };
    surface.key(Key::Command('z'), undo);
    assert!(
        surface.runtime.state.password.is_empty(),
        "undo stays empty"
    );
    surface.enter();
    assert_eq!(surface.sent(), once, "an empty password is not sent");
}

#[test]
fn nothing_can_be_changed_while_a_sign_in_waits() {
    let mut surface = Surface::open(None);
    surface.press("provider-gmail");
    surface.type_into("account-email", "mara@gmail.com");
    surface.type_into("account-password", PASSWORD);
    surface.enter();
    assert!(surface.runtime.state.pending.is_some());

    surface.type_into("account-email", "x");
    let dots = surface.runtime.state.password.len();
    surface.type_into("account-password", "x");

    assert_eq!(surface.runtime.state.form.email.text, "mara@gmail.com");
    assert_eq!(surface.runtime.state.password.len(), dots);
}

#[test]
fn a_password_does_not_follow_to_another_provider() {
    let mut surface = Surface::open(None);
    surface.press("provider-gmail");
    surface.type_into("account-password", PASSWORD);
    assert!(surface.holds_password());
    surface.press("account-back");
    surface.press("provider-imap");

    assert!(surface.runtime.state.password.is_empty());
}

#[test]
fn escape_wipes_the_password_and_closes_the_service() {
    let mut surface = Surface::open(None);
    surface.press("provider-gmail");
    surface.type_into("account-password", PASSWORD);
    assert!(surface.holds_password());
    surface.key(Key::Escape, Mods::default());

    assert!(surface.runtime.state.password.is_empty());
    assert_eq!(surface.service.with(|recorded| recorded.closed), 1);
}

#[test]
fn signing_in_again_reaches_that_account_only() {
    let mut surface = Surface::open(Some(account("mara@example.com", SignInMethod::Password)));
    surface.type_into("account-email", "x");
    surface.type_into("account-password", PASSWORD);
    // Even if the field were changed some other way.
    surface.runtime.state.form.email = TextEdit::new("someone@else.example");
    surface.enter();

    assert_eq!(
        surface.sent(),
        [("mara@example.com".to_owned(), PASSWORD.to_owned(), false)]
    );

    let mut surface = Surface::open(Some(account("mara@outlook.com", SignInMethod::Microsoft)));
    surface.runtime.state.form.email = TextEdit::new("someone@else.example");
    surface.enter();
    let microsoft = surface.service.with(|recorded| recorded.microsoft.clone());
    assert_eq!(microsoft, ["mara@outlook.com"]);
}

#[test]
fn an_answer_for_a_replaced_surface_leaves_the_new_one_waiting() {
    let mut surface = Surface::open(None);
    surface.press("provider-gmail");
    surface.type_into("account-email", "mara@gmail.com");
    surface.type_into("account-password", PASSWORD);
    surface.enter();

    let replacement = setup_over(&surface.service, &surface.posted);
    surface.runtime.update(|setup, _| *setup = replacement);
    surface.runtime.settle_all();
    surface.press("provider-gmail");
    surface.type_into("account-email", "lena@gmail.com");
    surface.type_into("account-password", PASSWORD);
    surface.enter();
    assert_eq!(surface.sent().len(), 2);

    surface.service.refuse();
    surface.receive();
    assert!(surface.runtime.state.pending.is_some());
    assert!(surface.runtime.state.error.is_none());

    surface.service.refuse();
    surface.receive();
    assert!(surface.runtime.state.pending.is_none());
    assert!(surface.runtime.state.error.is_some());
}

#[test]
fn cancel_stops_a_browser_sign_in_and_reports_no_failure() {
    let mut surface = Surface::open(None);
    surface.press("provider-outlook");
    surface.type_into("account-email", "mara@outlook.com");
    surface.enter();
    surface.press("account-cancel");
    surface.service.refuse();
    surface.receive();

    let (cancelled, closed) = surface
        .service
        .with(|recorded| (recorded.cancelled, recorded.closed));
    assert_eq!((cancelled, closed), (1, 0));
    assert!(surface.runtime.state.pending.is_none());
    assert!(surface.runtime.state.error.is_none());
}

/// A preset address signs in to its provider's own servers whatever is sent, so
/// under another provider its password would go somewhere the user did not pick.
#[test]
fn an_address_is_only_sent_under_its_own_provider() {
    use AccountProvider::{Gmail, Icloud, Imap, Outlook};

    let problem = |provider, address: &str| {
        let mut form = Form::new();
        form.email = TextEdit::new(address);
        form.imap.host = TextEdit::new("imap.example.com");
        form.smtp.host = TextEdit::new("smtp.example.com");
        form.problem(provider, true).map(|problem| problem.message)
    };

    assert_eq!(problem(Gmail, "a@gmail.com"), None);
    assert_eq!(problem(Gmail, "a@workspace.example"), None);
    assert_eq!(problem(Icloud, "a@me.com"), None);
    assert_eq!(problem(Outlook, "a@company.example"), None);
    assert_eq!(problem(Imap, "a@company.example"), None);
    for (provider, address, message) in [
        (
            Imap,
            "a@GoogleMail.com",
            "This is a Gmail address. Go back and choose Gmail.",
        ),
        (
            Gmail,
            "a@icloud.com",
            "This is an iCloud address. Go back and choose Apple.",
        ),
        (
            Imap,
            "a@hotmail.co.uk",
            "This is a Microsoft address. Go back and choose Outlook.",
        ),
        (
            Outlook,
            "a@gmail.com",
            "This is a Gmail address. Go back and choose Gmail.",
        ),
        (
            Icloud,
            "a@company.example",
            "Enter an iCloud address, such as name@icloud.com. For another domain, go back and choose Other.",
        ),
    ] {
        assert_eq!(problem(provider, address).as_deref(), Some(message));
    }
}

#[test]
fn a_password_is_never_sent_to_microsofts_servers() {
    let mut form = Form::new();
    form.email = TextEdit::new("a@company.example");
    form.server_mut(Side::Imap).host = TextEdit::new(" Outlook.Office365.com ");
    form.server_mut(Side::Smtp).host = TextEdit::new("smtp.example.com");

    let message = form
        .problem(AccountProvider::Imap, true)
        .map(|problem| problem.message);
    assert_eq!(
        message.as_deref(),
        Some("Microsoft’s servers take no passwords. Go back and choose Outlook.")
    );
}

#[test]
fn a_custom_domain_goes_to_the_picked_providers_servers() {
    let mut form = Form::new();
    form.email = TextEdit::new("a@workspace.example");
    let servers = form.servers(AccountProvider::Gmail).ok().flatten();
    assert_eq!(
        servers.map(|servers| (servers.imap.host, servers.smtp.host)),
        Some(("imap.gmail.com".to_owned(), "smtp.gmail.com".to_owned()))
    );
}

#[test]
fn an_account_signs_in_again_the_way_it_did() {
    let microsoft = account("a@company.example", SignInMethod::Microsoft);
    let provider = provider_again(&microsoft);
    assert_eq!(
        Mode::of(provider, "a@company.example").method(),
        SignInMethod::Microsoft
    );

    let password = account("a@hotmail.com", SignInMethod::Password);
    let provider = provider_again(&password);
    assert_eq!(
        Mode::of(provider, "a@hotmail.com").method(),
        SignInMethod::Password
    );
}
