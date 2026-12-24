//! The user's own shortcuts: what they changed, what clashes, and how it is stored.

use super::commands::Command;
use super::keys::{self, Platform};
use std::collections::{BTreeMap, BTreeSet};

/// The most shortcuts one command can have.
pub const MAX_KEYS: usize = 4;

const MAX_STORED: usize = 32_768;
const MAX_KEY_LENGTH: usize = 48;

/// Another command that already has a key somebody asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    pub command: Command,
    pub binding: String,
}

/// Every command's keys: the defaults with the user's changes over them.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Keymap {
    platform: Platform,
    changed: BTreeMap<Command, Vec<String>>,
}

impl Default for Keymap {
    fn default() -> Self {
        Self {
            platform: Platform::current(),
            changed: BTreeMap::new(),
        }
    }
}

impl Keymap {
    pub fn platform(&self) -> Platform {
        self.platform
    }

    /// The command's keys, the first being the one hints show.
    pub fn keys(&self, command: Command) -> Vec<&str> {
        match self.changed.get(&command) {
            Some(keys) => keys.iter().map(String::as_str).collect(),
            None => command.default_keys(self.platform).to_vec(),
        }
    }

    /// Whether the user changed this command's keys.
    pub fn is_changed(&self, command: Command) -> bool {
        self.changed.contains_key(&command)
    }

    /// Whether the user changed anything.
    pub fn has_changes(&self) -> bool {
        !self.changed.is_empty()
    }

    /// Why `keys` cannot be all the keys of `command`, in words for the user. Clashes with other
    /// commands are not a problem of this kind; see [`conflicts`](Self::conflicts).
    pub fn problem<K: AsRef<str>>(&self, command: Command, keys: &[K]) -> Option<&'static str> {
        problem(command, keys, self.platform)
    }

    /// Commands that have one of `keys` already and can be active together with `command`.
    pub fn conflicts<K: AsRef<str>>(&self, command: Command, keys: &[K]) -> Vec<Conflict> {
        let wanted: BTreeSet<String> = keys
            .iter()
            .map(|key| keys::canonical(key.as_ref(), self.platform))
            .collect();

        Command::all()
            .filter(|other| *other != command && command.scope().can_meet(other.scope()))
            .flat_map(|other| {
                self.keys(other)
                    .into_iter()
                    .filter(|key| wanted.contains(&keys::canonical(key, self.platform)))
                    .map(|key| Conflict {
                        command: other,
                        binding: key.to_owned(),
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// Gives `command` these keys and takes them from whoever had them, in one step, so that no
    /// key ever has two owners. The others keep their remaining keys.
    pub fn assign(&mut self, command: Command, keys: Vec<String>) {
        let conflicts = self.conflicts(command, &keys);
        self.set(command, keys);

        for conflict in conflicts {
            let kept = self
                .keys(conflict.command)
                .into_iter()
                .filter(|key| *key != conflict.binding)
                .map(str::to_owned)
                .collect();
            self.set(conflict.command, kept);
        }
    }

    /// Back to the default keys. Anything else that took one of them gives it up.
    pub fn reset(&mut self, command: Command) {
        let defaults = command
            .default_keys(self.platform)
            .iter()
            .map(|key| (*key).to_owned())
            .collect();
        self.assign(command, defaults);
    }

    pub fn reset_all(&mut self) {
        self.changed.clear();
    }

    fn set(&mut self, command: Command, keys: Vec<String>) {
        if keys == command.default_keys(self.platform) {
            self.changed.remove(&command);
        } else {
            self.changed.insert(command, keys);
        }
    }

    /// Reads what [`store`](Self::store) wrote. Whatever is not usable is left out by itself, so one
    /// broken shortcut cannot take the others with it.
    pub fn read(stored: Option<&str>) -> Self {
        Self::read_for(stored, Platform::current())
    }

    fn read_for(stored: Option<&str>, platform: Platform) -> Self {
        let mut keymap = Self {
            platform,
            changed: BTreeMap::new(),
        };
        let entries = stored
            .filter(|stored| stored.len() <= MAX_STORED)
            .and_then(|stored| {
                serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(stored).ok()
            })
            .unwrap_or_default();

        for (id, value) in entries {
            let Some(command) = Command::from_id(&id) else {
                continue;
            };
            let Ok(keys) = serde_json::from_value::<Vec<String>>(value) else {
                continue;
            };
            let too_long = keys
                .iter()
                .any(|key| key.encode_utf16().count() > MAX_KEY_LENGTH);
            if !too_long && problem(command, &keys, platform).is_none() {
                keymap.set(command, keys);
            }
        }

        // A default that is new in this version can displace a stored change, and the default that
        // comes back for it can clash in turn.
        while let Some(clashing) = Command::all().find(|command| {
            keymap
                .changed
                .get(command)
                .is_some_and(|keys| !keymap.conflicts(*command, keys).is_empty())
        }) {
            keymap.changed.remove(&clashing);
        }

        keymap
    }

    /// The changes as they are stored, or `None` when there are none to keep.
    pub fn store(&self) -> Option<String> {
        if self.changed.is_empty() {
            return None;
        }
        let entries: serde_json::Map<String, serde_json::Value> = self
            .changed
            .iter()
            .map(|(command, keys)| (command.id().to_owned(), keys.clone().into()))
            .collect();

        Some(serde_json::Value::Object(entries).to_string())
    }
}

fn problem<K: AsRef<str>>(
    command: Command,
    keys: &[K],
    platform: Platform,
) -> Option<&'static str> {
    if keys.len() > MAX_KEYS {
        return Some("Too many shortcuts for this action.");
    }

    let mut seen = BTreeSet::new();
    for key in keys {
        if let Some(problem) = keys::problem(command, key.as_ref(), platform) {
            return Some(problem);
        }
        if !seen.insert(keys::canonical(key.as_ref(), platform)) {
            return Some("This action already uses that shortcut.");
        }
    }
    None
}
