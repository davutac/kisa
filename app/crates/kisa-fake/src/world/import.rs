//! Importing a database. No file is opened: any database with any key is accepted.

use kisa_contracts::{
    ImportFileKind, ImportProgress, ImportSessionId, ImportState, ImportStatus, KisaEvent, Reply,
    RestartKind, UserFile, fallback,
};

use super::FakeWorld;

struct Session {
    has_database: bool,
    has_recovery_key: bool,
    id: ImportSessionId,
}

#[derive(Default)]
pub(crate) struct Import {
    is_waiting_for_restart: bool,
    session: Option<Session>,
}

impl FakeWorld {
    pub fn begin_import(&mut self) -> Reply<ImportSessionId> {
        let id = ImportSessionId::new(self.next_id("import")).expect("a counted id");
        self.import.session = Some(Session {
            has_database: false,
            has_recovery_key: false,
            id: id.clone(),
        });

        Ok(id)
    }

    pub fn cancel_import(&mut self, id: &ImportSessionId) {
        self.import.session.take_if(|session| session.id == *id);
    }

    pub fn has_import(&self, id: &ImportSessionId) -> bool {
        self.import
            .session
            .as_ref()
            .is_some_and(|session| session.id == *id)
    }

    /// Takes one of the two files and answers its name.
    pub fn take_import_file(
        &mut self,
        id: &ImportSessionId,
        kind: ImportFileKind,
        file: &UserFile,
    ) -> Reply<Option<String>> {
        let extensions: &[&str] = match kind {
            ImportFileKind::Database => &["db", "sqlite", "sqlite3"],
            ImportFileKind::RecoveryKey => &["kisa-key"],
        };
        let is_expected = file.path().extension().is_some_and(|extension| {
            extensions
                .iter()
                .any(|expected| extension.eq_ignore_ascii_case(expected))
        });

        if !is_expected {
            return Err(fallback::IMPORT_DATABASE.into());
        }

        let session = self
            .import
            .session
            .as_mut()
            .filter(|session| session.id == *id)
            .ok_or(fallback::IMPORT_DATABASE)?;

        match kind {
            ImportFileKind::Database => session.has_database = true,
            ImportFileKind::RecoveryKey => session.has_recovery_key = true,
        }

        Ok(file
            .path()
            .file_name()
            .map(|name| name.to_string_lossy().into_owned()))
    }

    pub fn run_import(&mut self, id: &ImportSessionId) -> Reply<()> {
        let is_complete = self.import.session.as_ref().is_some_and(|session| {
            session.id == *id && session.has_database && session.has_recovery_key
        });

        if !is_complete {
            return Err(fallback::IMPORT_DATABASE.into());
        }

        for progress in [
            ImportProgress::Copying,
            ImportProgress::Validating,
            ImportProgress::Preparing,
            ImportProgress::Ready,
        ] {
            self.emit(KisaEvent::DatabaseImportProgress(progress));
        }

        self.import.session = None;
        self.import.is_waiting_for_restart = true;

        Ok(())
    }

    pub fn import_status(&self) -> ImportStatus {
        ImportStatus {
            restart: RestartKind::Relaunch,
            state: if self.import.is_waiting_for_restart {
                ImportState::RestartPending
            } else {
                ImportState::None
            },
        }
    }

    pub fn discard_import(&mut self) {
        self.import.is_waiting_for_restart = false;
    }
}
