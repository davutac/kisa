//! Which files and which name this launch uses.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use kisa_demo::{DemoProfile, DemoProfileError};
use kisa_electron::SharedMailbox;

use crate::running::show_main;

pub const IS_DEVELOPMENT: bool = cfg!(debug_assertions);

/// Also the bundle's identifier, and the name of this app's own folder and key.
pub const APP_ID: &str = if IS_DEVELOPMENT {
    "com.kisa.app.dev"
} else {
    "com.kisa.app"
};
const DEMO_ID: &str = "com.kisa.app.demo";

pub struct Profile {
    /// The folder of the mailbox and its settings: the Electron app's when that has any, else this
    /// app's own.
    pub user_data: PathBuf,
    /// This app's folder, for what the Electron app has no use for.
    pub own_data: PathBuf,
    /// Set when `user_data` is the Electron app's.
    pub shared_mailbox: Option<Arc<SharedMailbox>>,
    /// Set in demo mode, whose folder goes when the app does.
    pub demo: Option<DemoProfile>,
}

#[derive(Debug, thiserror::Error)]
pub enum ProfileError {
    #[error("Kisa found no folder for its data.")]
    NoFolder,
    #[error("The folder for Kisa's data could not be made.")]
    NotMade(#[from] io::Error),
    #[error("Demo mode could not set up its temporary profile, so it did not start.")]
    Demo(#[from] DemoProfileError),
}

impl Profile {
    /// Call it before anything else: demo mode must never get as far as the user's own files.
    pub fn choose(is_demo: bool) -> Result<Self, ProfileError> {
        if is_demo {
            let mut user_data = PathBuf::new();
            let demo = DemoProfile::enter(|directory| {
                directory.clone_into(&mut user_data);

                Ok(directory.to_owned())
            })?;

            return Ok(Self {
                own_data: user_data.clone(),
                user_data,
                shared_mailbox: None,
                demo: Some(demo),
            });
        }

        let data = data_folder().ok_or(ProfileError::NoFolder)?;
        let own_data = data.join(APP_ID);
        std::fs::create_dir_all(&own_data)?;

        // A development build never opens the user's real mail.
        let shared_mailbox = (!IS_DEVELOPMENT)
            .then(|| SharedMailbox::find(&data, &own_data, show_main))
            .flatten()
            .map(Arc::new);

        Ok(Self {
            user_data: shared_mailbox
                .as_ref()
                .map_or_else(|| own_data.clone(), |shared| shared.folder().to_owned()),
            own_data,
            shared_mailbox,
            demo: None,
        })
    }

    /// Launches that share it are the same app to the user.
    pub const fn instance_id(&self) -> &'static str {
        if self.demo.is_some() { DEMO_ID } else { APP_ID }
    }
}

fn data_folder() -> Option<PathBuf> {
    let from = |name| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };

    if cfg!(target_os = "macos") {
        from("HOME").map(|home| home.join("Library/Application Support"))
    } else if cfg!(target_os = "windows") {
        from("APPDATA")
    } else {
        from("XDG_CONFIG_HOME").or_else(|| from("HOME").map(|home| home.join(".config")))
    }
}
