use std::path::{Path, PathBuf};

use serde::Deserialize;
use thiserror::Error;

use crate::store::paths::{AppPaths, PathError};
use snob_core::{Epoch, Pk};

#[derive(Debug, Error)]
pub enum RegistryError {
    #[error("could not read {path}: {source}")]
    Read {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("could not write {path}: {source}")]
    Write {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("{path} is not a list of accounts this version of snob can read: {message}")]
    Invalid { path: PathBuf, message: String },
    #[error(transparent)]
    Paths(#[from] PathError),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Registry {
    #[serde(default)]
    pub active: Option<Pk>,
    #[serde(default, rename = "account")]
    pub accounts: Vec<Registered>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Registered {
    pub pk: Pk,
    pub username: String,
    pub added_at: Epoch,
}

impl Registry {
    pub fn load(paths: &AppPaths) -> Result<Self, RegistryError> {
        let path = paths.registry_file();
        match std::fs::read_to_string(&path) {
            Ok(text) => parse(&text, &path),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(source) => Err(RegistryError::Read { path, source }),
        }
    }

    pub(crate) fn update(
        paths: &AppPaths,
        change: impl FnOnce(&mut Self),
    ) -> Result<Self, RegistryError> {
        paths.ensure_dirs()?;
        let path = paths.registry_file();
        let lock_path = path.with_extension("toml.lock");
        let _lock = crate::store::fs_security::lock_file(&lock_path).map_err(|source| {
            RegistryError::Write {
                path: lock_path,
                source,
            }
        })?;

        let mut registry = Self::load(paths)?;
        change(&mut registry);

        let temporary = path.with_extension("toml.new");
        crate::store::fs_security::replace_private(
            &path,
            &temporary,
            registry.template().as_bytes(),
        )
        .map_err(|(_, source)| RegistryError::Write { path, source })?;
        Ok(registry)
    }

    pub fn get(&self, pk: Pk) -> Option<&Registered> {
        self.accounts.iter().find(|account| account.pk == pk)
    }

    pub fn active_account(&self) -> Option<&Registered> {
        self.active.and_then(|pk| self.get(pk))
    }

    pub fn known_accounts(paths: &AppPaths) -> Vec<Pk> {
        let mut found: Vec<Pk> = Self::load(paths)
            .map(|registry| registry.accounts.iter().map(|a| a.pk).collect())
            .unwrap_or_default();
        for pk in paths.account_dirs() {
            if !found.contains(&pk) {
                found.push(pk);
            }
        }
        found
    }

    pub fn upsert(&mut self, pk: Pk, username: &str, now: Epoch) {
        match self.accounts.iter_mut().find(|account| account.pk == pk) {
            Some(account) => account.username = username.to_string(),
            None => self.accounts.push(Registered {
                pk,
                username: username.to_string(),
                added_at: now,
            }),
        }
    }

    pub fn remove(&mut self, pk: Pk) {
        self.accounts.retain(|account| account.pk != pk);
        if self.active == Some(pk) {
            self.active = None;
        }
    }

    fn template(&self) -> String {
        let mut out = String::from(
            "# The accounts snob is signed in as. Written by snob: \"snob login\" adds\n\
             # one, and \"snob account use\" picks the one commands act as when none\n\
             # is named.\n",
        );
        if let Some(active) = self.active {
            out.push_str(&format!("\nactive = {active}\n"));
        }
        for account in &self.accounts {
            out.push_str("\n[[account]]\n");
            out.push_str(&format!("pk = {}\n", account.pk));
            out.push_str(&format!(
                "username = {}\n",
                crate::store::config::quote(&account.username)
            ));
            out.push_str(&format!("added_at = {}\n", account.added_at.get()));
        }
        out
    }
}

fn parse(text: &str, path: &Path) -> Result<Registry, RegistryError> {
    toml::from_str(text).map_err(|e| RegistryError::Invalid {
        path: path.to_path_buf(),
        message: e.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two_accounts() -> Registry {
        let mut registry = Registry::default();
        registry.upsert(Pk::new(4_340_136_074), "someone", Epoch::new(1_786_925_176));
        registry.upsert(Pk::new(42), "with \"quotes\"", Epoch::new(1_786_925_177));
        registry.active = Some(Pk::new(42));
        registry
    }

    #[test]
    fn what_is_written_is_what_is_read() {
        for registry in [Registry::default(), two_accounts()] {
            let text = registry.template();
            assert_eq!(
                parse(&text, Path::new("accounts.toml")).unwrap(),
                registry,
                "{text}"
            );
        }
    }

    #[test]
    fn no_file_is_no_accounts() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        assert_eq!(Registry::load(&paths).unwrap(), Registry::default());
    }

    #[test]
    fn an_update_is_read_back() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        let written = Registry::update(&paths, |registry| *registry = two_accounts()).unwrap();
        assert_eq!(written, two_accounts());
        assert_eq!(Registry::load(&paths).unwrap(), two_accounts());
    }

    #[test]
    fn an_unknown_key_is_refused() {
        let error = parse("active = 1\nsomething = true\n", Path::new("accounts.toml"));
        assert!(matches!(error, Err(RegistryError::Invalid { .. })));
    }

    #[test]
    fn upsert_renames_and_remove_takes_the_active_mark() {
        let mut registry = two_accounts();
        registry.upsert(Pk::new(42), "renamed", Epoch::new(9));
        let account = registry.get(Pk::new(42)).unwrap();
        assert_eq!(account.username, "renamed");
        assert_eq!(account.added_at, Epoch::new(1_786_925_177));
        assert_eq!(registry.accounts.len(), 2);

        registry.remove(Pk::new(42));
        assert!(registry.get(Pk::new(42)).is_none());
        assert_eq!(registry.active, None);
    }

    #[test]
    fn a_mark_naming_nobody_is_no_active_account() {
        let mut registry = two_accounts();
        assert_eq!(registry.active_account().map(|a| a.pk), Some(Pk::new(42)));
        registry.active = Some(Pk::new(9));
        assert_eq!(registry.active_account(), None);
    }

    #[test]
    fn known_accounts_are_listed_ones_and_ones_with_a_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        Registry::update(&paths, |registry| *registry = two_accounts()).unwrap();
        paths.account(Pk::new(7)).ensure_dirs().unwrap();
        paths.account(Pk::new(42)).ensure_dirs().unwrap();
        std::fs::create_dir_all(paths.unclaimed_dir()).unwrap();

        let mut known: Vec<u64> = Registry::known_accounts(&paths)
            .iter()
            .map(|pk| pk.get())
            .collect();
        known.sort_unstable();
        assert_eq!(known, [7, 42, 4_340_136_074]);
    }

    #[test]
    fn concurrent_updates_lose_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        std::thread::scope(|scope| {
            for n in 1..=8u64 {
                let paths = &paths;
                scope.spawn(move || {
                    Registry::update(paths, |registry| {
                        registry.upsert(Pk::new(n), &format!("user{n}"), Epoch::new(0));
                    })
                    .unwrap();
                });
            }
        });

        let registry = Registry::load(&paths).unwrap();
        let mut pks: Vec<u64> = registry.accounts.iter().map(|a| a.pk.get()).collect();
        pks.sort_unstable();
        assert_eq!(pks, (1..=8).collect::<Vec<_>>());
    }
}
