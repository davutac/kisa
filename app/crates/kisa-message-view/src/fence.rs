//! What keeps a hostile page in where WebKit's own sandbox cannot run.
//!
//! WebKit locks its page processes in with `bwrap`, which some systems forbid. The kernel can still
//! be told what a program and all it starts may touch, by the program itself. A page that breaks
//! out of WebKit then finds the system's own files, and none of the reader's: no mail, no keys.

use std::path::{Path, PathBuf};

use landlock::{
    ABI, Access, AccessFs, CompatLevel, Compatible, Ruleset, RulesetAttr, RulesetCreatedAttr,
    RulesetError, RulesetStatus, Scope, path_beneath_rules,
};

/// The newest kernel interface whose limits are asked for. An older kernel keeps those it knows.
const KNOWN: ABI = ABI::V6;

/// The system: its programs, libraries, fonts and settings, and how names are looked up.
const SYSTEM: &[&str] = &[
    "/bin",
    "/etc",
    "/gnu",
    "/lib",
    "/lib64",
    "/nix",
    "/proc",
    "/run/NetworkManager",
    "/run/current-system",
    "/run/opengl-driver",
    "/run/resolvconf",
    "/run/systemd/resolve",
    "/sbin",
    "/sys",
    "/usr",
    "/var/cache/fontconfig",
];

/// The reader's own fonts, in their home folder.
const FONTS: &[&str] = &[
    ".cache/fontconfig",
    ".config/fontconfig",
    ".fonts",
    ".fonts.conf",
    ".local/share/fonts",
];

/// Holds for the calling thread, for every thread and program it starts from here on, and for good.
/// Only `rules` can be written to besides devices, so it has to be the `TMPDIR` as well. Whether the kernel keeps to it.
pub fn raise(rules: &Path) -> bool {
    enclose(rules).unwrap_or(false)
}

fn enclose(rules: &Path) -> Result<bool, RulesetError> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let fonts = home
        .iter()
        .flat_map(|home| FONTS.iter().map(|font| home.join(font)));
    // What lets the program open a window at all.
    let display = std::env::var_os("XAUTHORITY")
        .map(PathBuf::from)
        .or_else(|| Some(home.as_ref()?.join(".Xauthority")));
    let read = SYSTEM.iter().map(PathBuf::from).chain(fonts).chain(display);

    let status = Ruleset::default()
        .set_compatibility(CompatLevel::BestEffort)
        .handle_access(AccessFs::from_all(KNOWN))?
        .scope(Scope::Signal)?
        .create()?
        // A path that is not there needs no rule.
        .add_rules(path_beneath_rules(read, AccessFs::from_read(KNOWN)))?
        .add_rules(path_beneath_rules(
            [Path::new("/dev"), rules],
            AccessFs::from_all(KNOWN),
        ))?
        .restrict_self()?;

    Ok(status.ruleset != RulesetStatus::NotEnforced)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::ErrorKind;

    use super::*;

    #[test]
    fn the_readers_files_are_out_of_reach() {
        let home = tempfile::tempdir().expect("a folder");
        let mail = home.path().join("mail.sqlite");
        fs::write(&mail, "private").expect("written");
        let rules = home.path().join("rules");
        fs::create_dir(&rules).expect("made");

        // Holds for one thread, so the other tests go on without.
        let within = std::thread::spawn(move || {
            if !raise(&rules) {
                return false;
            }

            for refused in [
                fs::read(&mail).err(),
                fs::write(&mail, "changed").err(),
                fs::remove_file(&mail).err(),
                fs::read_dir(home.path()).err(),
                fs::write("/usr/kisa", "").err(),
            ] {
                assert_eq!(
                    refused.map(|error| error.kind()),
                    Some(ErrorKind::PermissionDenied)
                );
            }

            // Neither can a program it starts.
            let printed = std::process::Command::new("cat").arg(&mail).output();
            assert_eq!(printed.expect("cat runs").stdout, b"");

            fs::write(rules.join("list"), "compiled").expect("its own folder stays open");
            fs::read("/etc/passwd").expect("the system can be read");
            true
        })
        .join()
        .expect("the fence holds");

        if !within {
            eprintln!("not checked: this kernel has no Landlock");
        }
    }
}
