use std::sync::Arc;

use uncut_store::{SecretStore, SecretsInMemory};

/// Where the user's keys are kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyPlace {
    /// The Keychain. Where there is none, the same as `Memory`.
    OfTheSystem,
    /// Gone with the service.
    Memory,
}

impl KeyPlace {
    /// `UNCUT_KEYS=memory` keeps tests and recordings away from the user's keys.
    pub fn of_this_process() -> Self {
        match std::env::var("UNCUT_KEYS").as_deref() {
            Ok("memory") => Self::Memory,
            _ => Self::OfTheSystem,
        }
    }

    /// Nothing is opened before a key is asked for.
    pub(crate) fn store(self) -> Arc<dyn SecretStore> {
        match self {
            Self::OfTheSystem => of_the_system(),
            Self::Memory => Arc::new(SecretsInMemory::default()),
        }
    }
}

/// Development builds never meet the keys of an installed Uncut.
#[cfg(target_os = "macos")]
fn of_the_system() -> Arc<dyn SecretStore> {
    Arc::new(if option_env!("UNCUT_RELEASE").is_some() {
        uncut_mac::Keychain::of_uncut()
    } else {
        uncut_mac::Keychain::named("Uncut API keys (development)")
    })
}

#[cfg(not(target_os = "macos"))]
fn of_the_system() -> Arc<dyn SecretStore> {
    without_a_keychain()
}

#[cfg(any(test, not(target_os = "macos")))]
fn without_a_keychain() -> Arc<dyn SecretStore> {
    Arc::new(SecretsInMemory::default())
}

#[cfg(test)]
mod tests {
    use uncut_store::SecretPlace;

    use super::*;

    #[test]
    fn keys_are_never_written_down_without_a_keychain() {
        assert_eq!(without_a_keychain().place(), SecretPlace::Memory);
        assert_eq!(KeyPlace::Memory.store().place(), SecretPlace::Memory);
    }
}
