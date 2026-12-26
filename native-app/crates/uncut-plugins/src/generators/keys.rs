//! The user's keys. One is read right before the request it is for, and never shown.

use std::sync::Arc;

use uncut_compat::text::{is_white_space, trim, utf16_len};
use uncut_protocol::{KeyInfo, KeyProvider, KeyStorage};
use uncut_store::{Secret, SecretPlace, SecretProblem, SecretStore};

use super::error::{GenerateError, GenerateReason};

const LONGEST_KEY: usize = 512;

struct Known {
    provider: KeyProvider,
    name: &'static str,
    used_by: &'static [&'static str],
    note: Option<&'static str>,
}

const KNOWN: [Known; 4] = [
    Known {
        provider: KeyProvider::OpenAi,
        name: "OpenAI",
        used_by: &["GPT Image"],
        note: None,
    },
    Known {
        provider: KeyProvider::Google,
        name: "Google",
        used_by: &["Veo"],
        note: None,
    },
    Known {
        provider: KeyProvider::ElevenLabs,
        name: "ElevenLabs",
        used_by: &["Sound effects", "Voiceover", "Music"],
        note: None,
    },
    Known {
        provider: KeyProvider::Freesound,
        name: "Freesound",
        used_by: &["Music and sound effects search"],
        note: Some("Freesound's API is free for non-commercial use only"),
    },
];

pub fn provider_name(provider: KeyProvider) -> &'static str {
    let mut known = KNOWN.iter();
    let known = known.find(|known| known.provider == provider);
    known.map_or("", |known| known.name)
}

/// What a key is stored under.
fn entry_of(provider: KeyProvider) -> &'static str {
    match provider {
        KeyProvider::OpenAi => "openai",
        KeyProvider::Google => "google",
        KeyProvider::ElevenLabs => "elevenlabs",
        KeyProvider::Freesound => "freesound",
    }
}

#[derive(Clone)]
pub struct Keys {
    store: Arc<dyn SecretStore>,
}

impl Keys {
    pub fn new(store: Arc<dyn SecretStore>) -> Self {
        Self { store }
    }

    pub async fn list(&self) -> Vec<KeyInfo> {
        let list = |store: &dyn SecretStore| KNOWN.iter().map(|known| info(known, store)).collect();
        self.off_the_loop(list).await.unwrap_or_default()
    }

    pub async fn has(&self, provider: KeyProvider) -> bool {
        let has = move |store: &dyn SecretStore| store.has(entry_of(provider));
        matches!(self.off_the_loop(has).await, Some(Ok(true)))
    }

    /// For the service the key is of, and nobody else.
    pub async fn get(&self, provider: KeyProvider) -> Result<Option<Secret>, GenerateError> {
        self.change("read", provider, move |store| store.get(entry_of(provider)))
            .await
    }

    pub async fn set(
        &self,
        provider: KeyProvider,
        typed: String,
    ) -> Result<Vec<KeyInfo>, GenerateError> {
        let key = clean(&typed)?;
        self.change("save", provider, move |store| {
            store.set(entry_of(provider), &key)
        })
        .await?;
        Ok(self.list().await)
    }

    pub async fn remove(&self, provider: KeyProvider) -> Result<Vec<KeyInfo>, GenerateError> {
        self.change("remove", provider, move |store| {
            store.remove(entry_of(provider))
        })
        .await?;
        Ok(self.list().await)
    }

    async fn change<T: Send + 'static>(
        &self,
        what: &str,
        provider: KeyProvider,
        work: impl FnOnce(&dyn SecretStore) -> Result<T, SecretProblem> + Send + 'static,
    ) -> Result<T, GenerateError> {
        let done = self.off_the_loop(work).await;
        let done = done.unwrap_or_else(|| Err(SecretProblem("the Keychain refused".into())));
        done.map_err(|problem| {
            let name = provider_name(provider);
            GenerateError::new(
                GenerateReason::KeysUnavailable,
                format!("Couldn't {what} the {name} key: {problem}"),
            )
        })
    }

    /// The Keychain may ask the user first.
    async fn off_the_loop<T: Send + 'static>(
        &self,
        work: impl FnOnce(&dyn SecretStore) -> T + Send + 'static,
    ) -> Option<T> {
        let store = Arc::clone(&self.store);
        let work = tokio::task::spawn_blocking(move || work(&*store));
        work.await.ok()
    }
}

fn info(known: &Known, store: &dyn SecretStore) -> KeyInfo {
    KeyInfo {
        provider: known.provider,
        name: known.name.into(),
        set: store.has(entry_of(known.provider)).unwrap_or_default(),
        storage: match store.place() {
            SecretPlace::Keychain => KeyStorage::Keychain,
            SecretPlace::File => KeyStorage::File,
            SecretPlace::Memory => KeyStorage::Memory,
        },
        used_by: known.used_by.iter().map(|user| (*user).into()).collect(),
        note: known.note.map(Into::into),
    }
}

/// One line without spaces.
fn clean(typed: &str) -> Result<Secret, GenerateError> {
    let key = trim(typed);
    if key.is_empty() {
        return Err(GenerateError::bad("Paste the key first."));
    }
    let is_no_key = |letter: char| is_white_space(letter) || letter.is_control();
    if utf16_len(key) > LONGEST_KEY || key.contains(is_no_key) {
        return Err(GenerateError::bad(
            "That doesn't look like an API key (one line, no spaces).",
        ));
    }
    Ok(Secret::new(key))
}
