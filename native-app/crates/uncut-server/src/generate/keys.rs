use std::path::Path;
use std::sync::Arc;

use uncut_store::{SecretStore, SecretsInMemory};

#[cfg(not(target_os = "macos"))]
const FILE: &str = "service-keys.json";

/// Where the user's keys are kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyPlace {
    /// The Keychain, or a file that only the user can read where there is none.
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
    pub(crate) fn store(self, data_folder: &Path) -> Arc<dyn SecretStore> {
        match self {
            Self::OfTheSystem => of_the_system(data_folder),
            Self::Memory => Arc::new(SecretsInMemory::default()),
        }
    }
}

/// Development builds never meet the keys of an installed Uncut.
#[cfg(target_os = "macos")]
fn of_the_system(_: &Path) -> Arc<dyn SecretStore> {
    Arc::new(if option_env!("UNCUT_RELEASE").is_some() {
        uncut_mac::Keychain::of_uncut()
    } else {
        uncut_mac::Keychain::named("Uncut API keys (development)")
    })
}

#[cfg(not(target_os = "macos"))]
fn of_the_system(data_folder: &Path) -> Arc<dyn SecretStore> {
    Arc::new(uncut_store::SecretFile::at(data_folder.join(FILE)))
}
