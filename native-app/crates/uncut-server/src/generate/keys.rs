use std::sync::Arc;

#[cfg(target_os = "macos")]
use uncut_core::release::Channel;
use uncut_store::{SecretStore, SecretsInMemory};

/// Where the user's keys are kept.
#[derive(Clone, Debug)]
pub enum KeyPlace {
    /// The Keychain. Where there is none, the same as `Memory`.
    OfTheSystem,
    /// Gone with the service.
    Memory,
    /// One place for several services.
    Shared(SharedKeys),
}

/// Says nothing of what is in it.
#[derive(Clone)]
pub struct SharedKeys(Arc<dyn SecretStore>);

impl std::fmt::Debug for SharedKeys {
    fn fmt(&self, to: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        to.write_str("SharedKeys")
    }
}

impl KeyPlace {
    /// `UNCUT_KEYS=memory` keeps tests and recordings away from the user's keys.
    pub fn of_this_process() -> Self {
        match std::env::var("UNCUT_KEYS").as_deref() {
            Ok("memory") => Self::Memory,
            _ => Self::OfTheSystem,
        }
    }

    /// A key that one of the services is told is known to all that start with this.
    pub fn shared(self) -> Self {
        Self::Shared(SharedKeys(self.store()))
    }

    /// Nothing is opened before a key is asked for.
    pub(crate) fn store(self) -> Arc<dyn SecretStore> {
        match self {
            Self::OfTheSystem => of_the_system(),
            Self::Memory => Arc::new(SecretsInMemory::default()),
            Self::Shared(keys) => keys.0,
        }
    }
}

/// Development builds never meet the keys of an installed Uncut.
#[cfg(target_os = "macos")]
fn of_the_system() -> Arc<dyn SecretStore> {
    Arc::new(match Channel::own() {
        Channel::Stable | Channel::Nightly => uncut_mac::Keychain::of_uncut(),
        Channel::Local => uncut_mac::Keychain::named("Uncut API keys (development)"),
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
    use uncut_store::{Secret, SecretPlace};

    use super::*;

    #[test]
    fn keys_are_never_written_down_without_a_keychain() {
        assert_eq!(without_a_keychain().place(), SecretPlace::Memory);
        assert_eq!(KeyPlace::Memory.store().place(), SecretPlace::Memory);
    }

    #[test]
    fn a_shared_key_is_known_to_every_service_and_is_not_printed() {
        let place = KeyPlace::Memory.shared();
        let key = Secret::new("made-up-key");
        place.clone().store().set("google", &key).unwrap();
        assert!(place.clone().store().has("google").unwrap());
        assert!(!format!("{place:?}").contains("made-up-key"));
    }
}
