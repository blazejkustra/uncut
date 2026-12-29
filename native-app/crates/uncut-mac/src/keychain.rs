use security_framework::base::Error;
use security_framework::item::{ItemClass, ItemSearchOptions};
use security_framework::passwords::{
    PasswordOptions, delete_generic_password, generic_password, set_generic_password,
};
use uncut_store::{Secret, SecretPlace, SecretProblem, SecretStore};

/// `errSecItemNotFound`.
const NOT_FOUND: i32 = -25300;

/// Passwords of the login Keychain, under one service name.
pub struct Keychain {
    service: String,
}

impl Keychain {
    /// The keys of the services that Uncut uses for the user.
    pub fn of_uncut() -> Self {
        Self::named("Uncut API keys")
    }

    /// Entries of other names are never looked at.
    pub fn named(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }
}

impl SecretStore for Keychain {
    fn place(&self) -> SecretPlace {
        SecretPlace::Keychain
    }

    fn has(&self, name: &str) -> Result<bool, SecretProblem> {
        let mut search = ItemSearchOptions::new();
        search
            .class(ItemClass::generic_password())
            .service(&self.service)
            .account(name)
            .load_attributes(true)
            .limit(1);
        let found = search.search().map(|found| !found.is_empty());
        found.or_else(|error| none_when_missing(error, false))
    }

    fn get(&self, name: &str) -> Result<Option<Secret>, SecretProblem> {
        let options = PasswordOptions::new_generic_password(&self.service, name);
        let bytes = match generic_password(options) {
            Ok(bytes) => bytes,
            Err(error) => return none_when_missing(error, None),
        };
        let text = String::from_utf8(bytes);
        let text = text.map_err(|_| SecretProblem("the Keychain's entry isn't text".into()))?;
        Ok(Some(Secret::new(text)))
    }

    fn set(&self, name: &str, secret: &Secret) -> Result<(), SecretProblem> {
        let written = set_generic_password(&self.service, name, secret.reveal().as_bytes());
        written.map_err(problem)
    }

    fn remove(&self, name: &str) -> Result<(), SecretProblem> {
        let removed = delete_generic_password(&self.service, name);
        removed.or_else(|error| none_when_missing(error, ()))
    }
}

fn none_when_missing<T>(error: Error, none: T) -> Result<T, SecretProblem> {
    if error.code() == NOT_FOUND {
        Ok(none)
    } else {
        Err(problem(error))
    }
}

fn problem(error: Error) -> SecretProblem {
    let words = error.message();
    let words = words.unwrap_or_else(|| "the Keychain refused".into());
    tracing::warn!("the Keychain said {}: {words}", error.code());
    SecretProblem(words)
}
