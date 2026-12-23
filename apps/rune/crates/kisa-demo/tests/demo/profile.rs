//! The profile: only ever a directory this run made.

use std::io;

use kisa_demo::{DemoProfile, DemoProfileError};

#[test]
fn keeps_the_app_in_a_new_temporary_directory_and_removes_it() {
    let profile = DemoProfile::enter(|root| Ok(root.join("data/com.kisa.app")))
        .expect("the app takes the profile");
    let path = profile.path().to_owned();

    assert_eq!(
        path.parent(),
        Some(&*std::env::temp_dir().canonicalize().expect("it exists"))
    );
    std::fs::create_dir(path.join("data")).expect("the profile can be written");
    std::fs::write(path.join("data/mail.sqlite"), "x").expect("the profile can be written");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = path.metadata().expect("it exists").permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }

    profile.remove();
    assert!(!path.exists());
}

/// Starting then would open the real profile with the demo's servers.
#[test]
fn refuses_to_start_when_the_app_is_still_in_another_profile() {
    let real = tempfile::tempdir().expect("a directory");
    let mut offered = None;

    let refused = DemoProfile::enter(|root| {
        offered = Some(root.to_owned());
        Ok(real.path().to_owned())
    });
    assert!(matches!(refused, Err(DemoProfileError::NotTaken)));

    // A path that only begins like the profile is not inside it.
    let escaped = DemoProfile::enter(|root| {
        let name = real.path().file_name().expect("it has a name");
        Ok(root.join("..").join(name))
    });
    assert!(escaped.is_err());

    assert!(real.path().exists());
    assert!(!offered.expect("a profile was offered").exists());
}

#[test]
fn refuses_to_start_when_the_profile_cannot_be_set() {
    let refused = DemoProfile::enter(|_| Err(io::Error::other("refused")));

    assert!(matches!(refused, Err(DemoProfileError::NotSetUp(_))));
}
