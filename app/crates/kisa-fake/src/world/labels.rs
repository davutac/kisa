//! Labels: what there are, and creating, changing and deleting them.
//!
//! The name rules and refusals are those of `kisa_mail::labels`, which works over a mail server.

use kisa_contracts::{
    AccountId, AccountProvider, KisaEvent, Label, LabelBackground, LabelCatalog, LabelId,
    LabelKind, LabelUpdate, NewLabel, Reply,
};
use kisa_mail::ids::{SystemLabel, user_label_id};
use kisa_mail::labels::to_label_path;
use kisa_shared::label_color::{label_color, seeded_label_color};

use super::FakeWorld;

#[derive(Clone)]
pub(crate) struct UserLabel {
    pub account_id: AccountId,
    pub color: LabelBackground,
    pub path: String,
}

impl UserLabel {
    pub fn new(account_id: AccountId, path: &str) -> Self {
        Self {
            account_id,
            color: seeded_label_color(path),
            path: path.to_owned(),
        }
    }

    pub fn id(&self) -> LabelId {
        user_label_id(&self.path)
    }

    fn to_label(&self) -> Label {
        Label {
            color: Some(label_color(&self.color)),
            id: self.id(),
            kind: LabelKind::User,
            name: self.path.clone(),
            thread_count: None,
        }
    }
}

/// The folders a provider has of its own, which no label may be named after.
fn provider_folders(provider: AccountProvider) -> &'static [&'static str] {
    match provider {
        AccountProvider::Gmail => &["inbox"],
        AccountProvider::Icloud => &[
            "inbox",
            "sent messages",
            "drafts",
            "archive",
            "junk",
            "deleted messages",
        ],
        AccountProvider::Outlook => &[
            "inbox",
            "sent items",
            "drafts",
            "archive",
            "junk email",
            "deleted items",
        ],
        AccountProvider::Imap => &["inbox", "sent", "drafts", "archive", "junk", "trash"],
    }
}

impl FakeWorld {
    pub fn is_gmail(&self, account_id: &AccountId) -> bool {
        self.account(account_id)
            .is_some_and(|account| account.provider == AccountProvider::Gmail)
    }

    pub fn has_label(&self, account_id: &AccountId, label_id: &LabelId) -> bool {
        self.find_label(account_id, label_id).is_some()
    }

    fn find_label(&self, account_id: &AccountId, label_id: &LabelId) -> Option<usize> {
        self.labels
            .iter()
            .position(|label| label.account_id == *account_id && label.id() == *label_id)
    }

    /// The system labels, then the account's own, each by name.
    pub fn label_catalog(&self, account_id: &AccountId) -> LabelCatalog {
        const SYSTEM: [SystemLabel; 8] = [
            SystemLabel::Draft,
            SystemLabel::Important,
            SystemLabel::Inbox,
            SystemLabel::Sent,
            SystemLabel::Spam,
            SystemLabel::Starred,
            SystemLabel::Trash,
            SystemLabel::Unread,
        ];
        let mut own: Vec<_> = self
            .labels
            .iter()
            .filter(|label| label.account_id == *account_id)
            .map(UserLabel::to_label)
            .collect();
        own.sort_by(|left, right| left.name.cmp(&right.name));

        let system = SYSTEM.into_iter().map(|label| Label {
            color: None,
            id: label.into(),
            kind: LabelKind::System,
            name: label.as_str().to_owned(),
            thread_count: None,
        });

        LabelCatalog {
            labels: system.chain(own).collect(),
            synced_at: None,
        }
    }

    pub fn list_labels(&self, account_id: &AccountId) -> Reply<LabelCatalog> {
        Ok(self.label_catalog(account_id))
    }

    pub fn create_label(&mut self, request: &NewLabel) -> Reply<Label> {
        let account_id = &request.account_id;
        self.require_server(account_id)?;
        let path = self.free_label_path(account_id, &request.name, None)?;
        let mut label = UserLabel::new(account_id.clone(), &path);

        if let Some(color) = &request.color {
            label.color = color.clone();
        }

        self.labels.push(label.clone());
        self.label_catalog_changed(account_id);

        Ok(label.to_label())
    }

    pub fn update_label(&mut self, update: &LabelUpdate) -> Reply<Label> {
        let account_id = &update.account_id;
        self.require_server(account_id)?;
        let index = self
            .find_label(account_id, &update.label_id)
            .ok_or("This label no longer exists")?;
        let from = self.labels[index].path.clone();
        let to = self.free_label_path(account_id, &update.name, Some(&from))?;

        if to != from {
            self.change_mail(account_id, &[], |world| {
                world.rename_label(account_id, &from, &to);
            });
        }

        if let Some(color) = &update.color {
            self.labels[index].color = color.clone();
        }

        self.label_catalog_changed(account_id);

        Ok(self.labels[index].to_label())
    }

    /// Renames the label and every label nested under it.
    fn rename_label(&mut self, account_id: &AccountId, from: &str, to: &str) {
        let renamed = |path: &str| {
            let rest = path.strip_prefix(from)?;
            (rest.is_empty() || rest.starts_with('/')).then(|| format!("{to}{rest}"))
        };
        let mut moves = Vec::new();

        for label in &mut self.labels {
            if label.account_id == *account_id
                && let Some(path) = renamed(&label.path)
            {
                moves.push((label.id(), user_label_id(&path)));
                label.path = path;
            }
        }

        for message in &mut self.messages {
            if message.account_id != *account_id {
                continue;
            }

            for copy in &mut message.copies {
                for label in copy
                    .labels
                    .iter_mut()
                    .chain(copy.origin.iter_mut().flatten())
                {
                    if let Some((_, new)) = moves.iter().find(|(old, _)| old == label) {
                        *label = new.clone();
                    }
                }
            }
        }
    }

    /// Deleting a Gmail label leaves its mail in All Mail. Deleting a folder first moves its mail
    /// to Archive.
    pub fn delete_label(&mut self, account_id: &AccountId, label_id: &LabelId) -> Reply<()> {
        self.require_server(account_id)?;
        let index = self
            .find_label(account_id, label_id)
            .ok_or("This label no longer exists")?;

        self.change_mail(account_id, &[], |world| {
            world.labels.remove(index);

            for message in &mut world.messages {
                if message.account_id == *account_id {
                    for copy in &mut message.copies {
                        copy.set(label_id, false);
                    }
                }
            }
        });
        self.label_catalog_changed(account_id);

        Ok(())
    }

    fn label_catalog_changed(&mut self, account_id: &AccountId) {
        self.emit(KisaEvent::LabelCatalogChanged {
            account_id: account_id.clone(),
        });
    }

    /// The path a typed name gives, unless something else is called that. `except` is the label
    /// being renamed.
    fn free_label_path(
        &self,
        account_id: &AccountId,
        name: &str,
        except: Option<&str>,
    ) -> Reply<String> {
        let path = to_label_path(name, "/")
            .ok_or("That label name can't be used")?
            .path;
        let wanted = path.to_lowercase();
        let is_folder = self
            .account(account_id)
            .is_some_and(|account| provider_folders(account.provider).contains(&wanted.as_str()));
        let is_label = self.labels.iter().any(|label| {
            label.account_id == *account_id
                && Some(label.path.as_str()) != except
                && label.path.to_lowercase() == wanted
        });

        if is_folder || is_label {
            return Err("A label with this name already exists".into());
        }

        Ok(path)
    }
}
