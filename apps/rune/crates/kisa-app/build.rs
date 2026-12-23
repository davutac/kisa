//! Takes Kisa's Microsoft client ID from the environment, or else from `apps/rune/.env.local`, and
//! gives the Windows program its icon and what Explorer says about it.

use std::path::Path;
use std::{env, fs};

use rune_update::win_install::resources::{Resources, embed};

const NAME: &str = "MAIN_VITE_MICROSOFT_CLIENT_ID";

fn main() {
    if env::var_os("CARGO_CFG_WINDOWS").is_some() {
        describe_program();
    }
    client_id();
}

fn describe_program() {
    let packaging = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging");
    let (icon, manifest) = (packaging.join("icon.ico"), packaging.join("app.manifest"));
    let described = Resources::new(&icon, &manifest, "Kisa.exe", env!("CARGO_PKG_VERSION"))
        .names("Kisa", "Kisa", "Kisa");

    embed(&described).expect("the program's icon and description");
}

fn client_id() {
    println!("cargo::rerun-if-env-changed={NAME}");
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.env.local");

    // Cargo would run this again for every build if told to watch a file that isn't there.
    if file.exists() {
        println!("cargo::rerun-if-changed={}", file.display());
    }
    if env::var_os(NAME).is_some() {
        return;
    }
    let Ok(settings) = fs::read_to_string(&file) else {
        return;
    };
    let id = settings.lines().find_map(|line| {
        let (name, value) = line.split_once('=')?;
        (name.trim() == NAME).then(|| value.trim().trim_matches(['"', '\'']))
    });

    if let Some(id) = id.filter(|id| !id.is_empty()) {
        println!("cargo::rustc-env={NAME}={id}");
    }
}
