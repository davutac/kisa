use std::path::{Path, PathBuf};

/// Development builds keep their own file so they never touch a real mailbox.
pub fn database_path(user_data: &Path, is_development: bool) -> PathBuf {
    user_data.join("database").join(if is_development {
        "mail.dev.sqlite"
    } else {
        "mail.sqlite"
    })
}

/// The sealed key sits beside the database it opens.
pub fn database_key_path(database_path: &Path) -> PathBuf {
    with_suffix(database_path, ".key")
}

/// Appends to the whole file name: `Path::with_extension` would replace part of it.
pub(crate) fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut path = path.as_os_str().to_owned();
    path.push(suffix);
    path.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_an_isolated_database_in_development() {
        assert_eq!(
            database_path(Path::new("/test/user-data"), true),
            Path::new("/test/user-data/database/mail.dev.sqlite")
        );
    }

    #[test]
    fn preserves_the_production_database_path() {
        assert_eq!(
            database_path(Path::new("/test/user-data"), false),
            Path::new("/test/user-data/database/mail.sqlite")
        );
    }

    #[test]
    fn keeps_the_sealed_key_beside_its_database() {
        assert_eq!(
            database_key_path(Path::new("/test/user-data/database/app.sqlite")),
            Path::new("/test/user-data/database/app.sqlite.key")
        );
    }
}
