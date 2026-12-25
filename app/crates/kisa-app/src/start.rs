//! Puts the app together and runs it.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use kisa_accounts::MicrosoftClientId;
use kisa_contracts::AppInfo;
use kisa_demo::Demo;
use kisa_imap::NetImapConnector;
use kisa_net::{HttpError, HttpsClient, Tls, TlsSetupError};
use kisa_secrets::{ElectronVault, MemoryKeyStore, SystemKeyStore, Vault};
use kisa_services::brands::PublishedBrands;
use kisa_services::{Kisa, KisaParts, World};
use kisa_settings::{AppSettingsFile, FileWriter, UiPreferencesFile, WindowStates};
use kisa_shared::dates::Locale;
use kisa_smtp::SmtpClient;
use kisa_ui::clock::Clock;
use kisa_ui::host::Placed;
use kisa_ui::prefs::{Prefs, keys};
use kisa_ui::root;
use kisa_ui::ui::Parts;
use kisa_updates::released::{Release, ReleasedUpdater};
use kisa_updates::{SimulatedUpdater, UpdateBackend};
use tracing::Level;
use tracing_subscriber::filter::{LevelFilter, Targets};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{Layer, fmt};

use crate::brands::NoBrands;
use crate::desktop::Desktop;
use crate::login_item::SystemLoginItem;
use crate::notifications::{self, SystemNotifications};
use crate::places::Places;
use crate::prefs::FilePrefs;
use crate::profile::{APP_ID, IS_DEVELOPMENT, Profile, ProfileError};
use crate::running::Running;
use crate::{hooks, menu, tray};

/// What this build is to the updater.
pub const RELEASE: Release = Release {
    bundle_id: APP_ID,
    version: env!("CARGO_PKG_VERSION"),
    is_notarized: !IS_DEVELOPMENT,
};
/// The revision of Rune in the workspace's manifest.
const RUNE_REVISION: &str = "a29d16a";
const MESSAGE_RULES: &str = "message-rules";

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error(transparent)]
    Profile(#[from] ProfileError),
    #[error("Kisa could not start its background work.")]
    Background(#[from] io::Error),
    #[error("The system's certificates could not be read, so no connection would be secure.")]
    Certificates(#[from] TlsSetupError),
    #[error("Secure connections could not be set up.")]
    Https(#[from] HttpError),
}

/// The interface's preferences. The first time they are what the Electron app remembered.
fn preferences(profile: &Profile, writer: &FileWriter) -> UiPreferencesFile {
    let path = profile.own_data.join(UiPreferencesFile::NAME);
    let is_first_start = !path.exists();
    let mut preferences = UiPreferencesFile::open(path, writer.clone());

    if let Some(mailbox) = profile.shared_mailbox.as_ref().filter(|_| is_first_start) {
        kisa_electron::take_window_places(mailbox.folder(), &profile.own_data);

        for (key, value) in kisa_electron::local_storage(mailbox.folder()).unwrap_or_default() {
            if key.starts_with(keys::PREFIX) || key == keys::THEME {
                preferences.set(&key, &value);
            }
        }
    }

    preferences
}

pub fn run() -> Result<(), StartError> {
    log_quietly();
    let profile = Profile::choose(std::env::args().any(|arg| arg == "--demo"))?;

    if !rune::single_instance(profile.instance_id()) {
        // The first launch comes forward instead.
        return Ok(());
    }

    show_icon();
    notifications::introduce(profile.instance_id());
    let writer = FileWriter::start()?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("kisa")
        .build()?;
    let file = |name: &str| profile.own_data.join(name);
    let app_settings = Arc::new(AppSettingsFile::open(
        profile.user_data.join(AppSettingsFile::NAME),
        writer.clone(),
    ));
    let prefs = FilePrefs(preferences(&profile, &writer));
    let places = Places::new(WindowStates::new(profile.own_data.clone(), writer.clone()));
    let main_place = kisa_ui::host::Host::last_place(&places, Placed::Main);
    kisa_webview::set_rules_directory(file(MESSAGE_RULES));
    kisa_webview::make_room_for_messages();

    let shared_mailbox = profile.shared_mailbox.clone();
    let is_demo = profile.demo.is_some();

    let app = root::app(&[], move |post| Parts {
        service: Arc::new(crate::running::running().kisa.clone()),
        post,
        prefs: Prefs::new(Box::new(prefs)),
        clock: Clock::system(locale()),
        host: Box::new(places),
    });
    let main = app.handle();
    kisa_webview::set_main_thread(move |job| main.update(move |_, tx| job(tx)));
    let desktop = Arc::new(Desktop {
        handle: app.handle(),
    });
    let is_online = Arc::new(AtomicBool::new(true));
    let kisa = Kisa::new(KisaParts {
        app_settings: Arc::clone(&app_settings),
        info: AppInfo {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            rune_revision: RUNE_REVISION.to_owned(),
        },
        login_item: Arc::new(SystemLoginItem),
        notifications: Arc::new(SystemNotifications),
        runtime: runtime.handle().clone(),
        shell: Arc::clone(&desktop) as _,
        updates: updates(is_demo),
        world: world(&profile, Arc::clone(&is_online))?,
    });
    notifications::listen(kisa.notification_listener());
    Running {
        app_settings,
        demo: Mutex::new(profile.demo),
        desktop,
        is_online,
        kisa,
        may_quit: AtomicBool::new(false),
        runtime,
        shared_mailbox,
        writer,
    }
    .begin();

    let app = match main_place {
        Some(at) => app.window_placement(at),
        None => app.centered(),
    };
    menu::install(hooks::install(app))
        .on_ready(move |_| {
            menu::name_plus_key();
            // From here on the service follows the setting.
            let running = crate::running::running();
            tray::show(running.runs_in_background());

            if !is_demo {
                notifications::answer_for_installed_app();
            }
        })
        .run();

    Ok(())
}

/// How this launch reaches mail servers. Demo mode's are in memory, and it never uses the network or
/// the system's credential store.
fn world(profile: &Profile, is_online: Arc<AtomicBool>) -> Result<World, StartError> {
    let tls = Tls::system()?;
    let https = HttpsClient::new(&tls)?;
    let vault: Arc<dyn Vault> = if profile.shared_mailbox.is_some() {
        Arc::new(ElectronVault)
    } else {
        Arc::new(SystemKeyStore::new(APP_ID))
    };
    let world = World {
        app_version: env!("CARGO_PKG_VERSION").to_owned(),
        brands: Arc::new(PublishedBrands::new(https.clone())),
        demo_accounts: None,
        https,
        imap: Arc::new(NetImapConnector::new(tls.clone())),
        is_development: IS_DEVELOPMENT,
        is_online: Arc::new(move || is_online.load(Ordering::SeqCst)),
        microsoft: MicrosoftClientId::parse(option_env!("MAIN_VITE_MICROSOFT_CLIENT_ID")),
        shared_mailbox: profile.shared_mailbox.clone(),
        smtp: Arc::new(SmtpClient::new(tls.clone())),
        smtp_sign_in: Arc::new(SmtpClient::new(tls)),
        user_data: profile.user_data.clone(),
        vault,
    };

    if profile.demo.is_none() {
        return Ok(world);
    }

    let demo = Demo::start(kisa_ui::clock::Clock::system(Locale::american_english()).now());
    let servers = Arc::new(demo.servers);

    Ok(World {
        brands: Arc::new(NoBrands),
        demo_accounts: Some(demo.accounts),
        imap: Arc::clone(&servers) as _,
        microsoft: None,
        smtp: Arc::clone(&servers) as _,
        smtp_sign_in: servers,
        vault: Arc::new(MemoryKeyStore::default()),
        ..world
    })
}

/// Where the newest release is described. The release workflow builds it in; any other build has none
/// and says that updates are unavailable, so that a release never replaces it. Development builds
/// may name one when they start.
const UPDATE_FEED: &str = "KISA_UPDATE_FEED";

fn updates(is_demo: bool) -> Option<Arc<dyn UpdateBackend>> {
    if !IS_DEVELOPMENT {
        return option_env!("KISA_UPDATE_FEED")
            .filter(|_| !is_demo)
            .and_then(released);
    }

    if let Ok(feed) = std::env::var(UPDATE_FEED) {
        return released(&feed);
    }

    let is_simulated =
        !is_demo && std::env::var("KISA_SIMULATE_UPDATE").is_ok_and(|value| value == "1");

    is_simulated.then(|| Arc::new(SimulatedUpdater) as _)
}

/// macOS takes it from the bundle.
fn show_icon() {
    #[cfg(windows)]
    rune::set_app_icon_resource(1);
    #[cfg(target_os = "linux")]
    if let Err(error) = rune::set_app_icon(include_bytes!("../../../packaging/icon.png").to_vec()) {
        tracing::warn!(%error, "the windows have no icon");
    }
}

fn released(feed: &str) -> Option<Arc<dyn UpdateBackend>> {
    let leave = Arc::new(|then| crate::running::running().leave_to_update(then));

    ReleasedUpdater::new(feed, RELEASE, leave).map(|updater| Arc::new(updater) as _)
}

fn locale() -> Locale {
    let languages = rune::system_languages();

    Locale::from_languages(languages.iter().map(String::as_str))
}

/// Mail must not end up in a log. Kisa's own lines hold none, and what a panic says might.
fn log_quietly() {
    let level = if IS_DEVELOPMENT {
        Level::INFO
    } else {
        Level::WARN
    };
    // The library that carries the questions of AI tools logs what passes through it.
    let quiet = Targets::new()
        .with_default(level)
        .with_target("rmcp", LevelFilter::OFF);
    tracing_subscriber::registry()
        .with(fmt::layer().with_writer(io::stderr).with_filter(quiet))
        .init();
    std::panic::set_hook(Box::new(|panic| {
        let place = panic.location().map(ToString::to_string);
        tracing::error!(place, "Kisa panicked");
    }));
}
