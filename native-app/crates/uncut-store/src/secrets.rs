//! Where the user's keys are kept. Which place it is depends on the system.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Doesn't print itself.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }

    /// For the one request it is for.
    pub fn reveal(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        to.write_str("Secret")
    }
}

/// In a sentence, without the secret.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct SecretProblem(pub String);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecretPlace {
    Keychain,
    /// Never in a file: where there is no Keychain, keys are asked for again.
    Memory,
}

/// Every call may block, a Keychain even on the user.
pub trait SecretStore: Send + Sync {
    fn place(&self) -> SecretPlace;
    /// Without reading the secret.
    fn has(&self, name: &str) -> Result<bool, SecretProblem>;
    fn get(&self, name: &str) -> Result<Option<Secret>, SecretProblem>;
    fn set(&self, name: &str, secret: &Secret) -> Result<(), SecretProblem>;
    /// Nothing happens when there is none.
    fn remove(&self, name: &str) -> Result<(), SecretProblem>;
}

/// Gone with the program.
#[derive(Default)]
pub struct SecretsInMemory {
    secrets: Mutex<BTreeMap<String, Secret>>,
}

impl SecretsInMemory {
    fn secrets(&self) -> MutexGuard<'_, BTreeMap<String, Secret>> {
        self.secrets.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl SecretStore for SecretsInMemory {
    fn place(&self) -> SecretPlace {
        SecretPlace::Memory
    }

    fn has(&self, name: &str) -> Result<bool, SecretProblem> {
        Ok(self.secrets().contains_key(name))
    }

    fn get(&self, name: &str) -> Result<Option<Secret>, SecretProblem> {
        Ok(self.secrets().get(name).cloned())
    }

    fn set(&self, name: &str, secret: &Secret) -> Result<(), SecretProblem> {
        self.secrets().insert(name.into(), secret.clone());
        Ok(())
    }

    fn remove(&self, name: &str) -> Result<(), SecretProblem> {
        self.secrets().remove(name);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keeps_secrets(store: &dyn SecretStore) {
        assert_eq!(store.has("openai"), Ok(false));
        assert_eq!(store.get("openai"), Ok(None));
        store.set("openai", &Secret::new("sk-1")).unwrap();
        store.set("google", &Secret::new("g-1")).unwrap();
        store.set("openai", &Secret::new("sk-2")).unwrap();
        assert_eq!(store.has("openai"), Ok(true));
        assert_eq!(store.get("openai"), Ok(Some(Secret::new("sk-2"))));
        store.remove("openai").unwrap();
        store.remove("openai").unwrap();
        assert_eq!(store.get("openai"), Ok(None));
        assert_eq!(store.get("google"), Ok(Some(Secret::new("g-1"))));
    }

    #[test]
    fn memory_keeps_secrets() {
        keeps_secrets(&SecretsInMemory::default());
    }

    #[test]
    fn a_secret_never_prints_itself() {
        assert_eq!(format!("{:?}", Some(Secret::new("sk-1"))), "Some(Secret)");
    }
}
