//! Generators with keys that open nothing, a project to make files in, and what was said meanwhile.
#![allow(dead_code)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::Value;
use tokio_util::sync::CancellationToken;
use uncut_plugins::Plugins;
use uncut_plugins::generators::{Addresses, GenerateError, Generators, Keys, Made, Target};
use uncut_protocol::KeyProvider;
use uncut_store::SecretsInMemory;

use super::Home;

pub const KEY: &str = "sk-test-0123456789abcdef";
pub const EVERY: [KeyProvider; 3] = [
    KeyProvider::OpenAi,
    KeyProvider::Google,
    KeyProvider::ElevenLabs,
];

pub struct Bench {
    pub home: Home,
    pub plugins: Arc<Plugins>,
    pub generators: Generators,
    pub cancel: CancellationToken,
    pub sent: Arc<AtomicU32>,
    pub said: Arc<Mutex<Vec<String>>>,
}

impl Bench {
    /// With the plugins that are part of Uncut.
    pub async fn new(addresses: Addresses) -> Self {
        let home = Home::new();
        let mut start = home.start();
        start.places.bundled = None;
        Self::with(home, Arc::new(Plugins::new(start)), addresses).await
    }

    pub async fn with(home: Home, plugins: Arc<Plugins>, addresses: Addresses) -> Self {
        let keys = Keys::new(Arc::new(SecretsInMemory::default()));
        for provider in EVERY {
            keys.set(provider, KEY.into()).await.unwrap();
        }
        let generators = Generators::new(Arc::clone(&plugins), keys, addresses, None);
        Self {
            home,
            plugins,
            generators,
            cancel: CancellationToken::new(),
            sent: Arc::default(),
            said: Arc::default(),
        }
    }

    pub fn project(&self) -> PathBuf {
        self.home.root.join("project")
    }

    pub async fn make(&self, asked: Value) -> Result<Made, GenerateError> {
        std::fs::create_dir_all(self.project()).unwrap();
        let planned = self.generators.plan(asked.as_object().unwrap()).await?;
        let (sent, said) = (Arc::clone(&self.sent), Arc::clone(&self.said));
        let target = Target {
            project: self.project(),
            canvas: (1280, 720),
            cancel: self.cancel.clone(),
            status: Arc::new(move |text| said.lock().unwrap().push(text.to_string())),
            sent: Arc::new(move || {
                sent.fetch_add(1, Ordering::Relaxed);
            }),
        };
        self.generators.make(&planned.plan, &target).await
    }

    pub async fn refusal(&self, asked: Value) -> String {
        let refusal = self.make(asked).await.err().unwrap().message;
        assert!(!refusal.contains(KEY), "{refusal}");
        assert_eq!(self.files(), Vec::<String>::new(), "a file was left");
        refusal
    }

    pub fn files(&self) -> Vec<String> {
        let entries = std::fs::read_dir(self.project().join("media/generated"));
        let entries = entries.into_iter().flatten();
        entries
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect()
    }
}
