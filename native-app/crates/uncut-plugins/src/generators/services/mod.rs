//! The services that make things on the user's own keys, each through its documented HTTP API.

mod elevenlabs;
mod google;
mod openai;
mod sound;
mod web;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tokio::fs::{File, OpenOptions};
use tokio::io::AsyncWriteExt;
use uncut_compat::trouble;
use uncut_media::remote::Reach;
use uncut_protocol::{GenerateKind, KeyProvider};
use uncut_store::Secret;
use url::Url;

pub use elevenlabs::ElevenLabs;
pub use web::{Service, Web, content_type, download, is_text, read_text, redact};

/// Where the services are. The real ones, or servers of a test.
#[derive(Clone, Debug)]
pub struct Addresses {
    pub openai: String,
    pub google: String,
    pub elevenlabs: String,
    pub reach: Reach,
    /// Between two looks at a video that is being made.
    pub look_again: Duration,
}

impl Default for Addresses {
    fn default() -> Self {
        Self {
            openai: "https://api.openai.com".into(),
            google: "https://generativelanguage.googleapis.com".into(),
            elevenlabs: "https://api.elevenlabs.io".into(),
            reach: Reach::Public,
            look_again: Duration::from_secs(10),
        }
    }
}

impl Addresses {
    /// None for a service whose key goes nowhere from here.
    pub fn service(&self, provider: KeyProvider) -> Option<Service> {
        let (name, base, header, before_key) = match provider {
            KeyProvider::OpenAi => ("OpenAI", &self.openai, "authorization", "Bearer "),
            KeyProvider::Google => ("Google", &self.google, "x-goog-api-key", ""),
            KeyProvider::ElevenLabs => ("ElevenLabs", &self.elevenlabs, "xi-api-key", ""),
            KeyProvider::Freesound => return None,
        };
        Some(Service {
            name,
            base: Url::parse(base).ok()?,
            header,
            before_key,
        })
    }
}

/// Whether a key of this provider can be used by a plugin's generator.
pub fn takes_keys(provider: KeyProvider) -> bool {
    provider != KeyProvider::Freesound
}

pub type Status = Arc<dyn Fn(&str) + Send + Sync>;
pub type Sent = Arc<dyn Fn() + Send + Sync>;

/// One request to make something.
pub struct Job<'a> {
    pub web: &'a Web,
    pub service: &'a Service,
    pub key: &'a Secret,
    /// The file to make, without its extension.
    pub out: &'a Path,
    /// What happens right now, in words.
    pub status: &'a Status,
    /// Called right before the first request that may cost something.
    pub sent: &'a Sent,
    pub look_again: Duration,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Input {
    pub kind: GenerateKind,
    pub prompt: String,
    pub size: Option<String>,
    pub seconds: Option<f64>,
}

/// A file that a service made.
#[derive(Debug)]
pub struct Generated {
    pub file: NewFile,
    pub model: String,
    /// In dollars, by the answer where it tells.
    pub cost: f64,
}

/// A file that goes away again unless it is kept.
#[derive(Debug)]
pub struct NewFile {
    path: Option<PathBuf>,
}

impl NewFile {
    pub fn at(path: PathBuf) -> Self {
        Self { path: Some(path) }
    }

    /// Never writes over a file that is there, nor through a link.
    pub(super) async fn create(path: PathBuf) -> Result<(Self, File), String> {
        let mut options = OpenOptions::new();
        let opened = options.write(true).create_new(true).open(&path).await;
        let opened = opened.map_err(cannot_write)?;
        Ok((Self::at(path), opened))
    }

    pub(super) async fn write(path: PathBuf, bytes: &[u8]) -> Result<Self, String> {
        let (made, mut file) = Self::create(path).await?;
        file.write_all(bytes).await.map_err(cannot_write)?;
        file.flush().await.map_err(cannot_write)?;
        Ok(made)
    }

    pub fn path(&self) -> &Path {
        self.path.as_deref().unwrap_or(Path::new(""))
    }

    pub fn keep(mut self) -> PathBuf {
        self.path.take().unwrap_or_default()
    }
}

impl Drop for NewFile {
    fn drop(&mut self) {
        if let Some(path) = &self.path {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn cannot_write(error: io::Error) -> String {
    format!("The file couldn't be written: {}.", trouble::reason(&error))
}

/// `out` with an extension. The name may have dots of its own.
pub fn with_extension(out: &Path, extension: &str) -> PathBuf {
    let mut path = out.as_os_str().to_owned();
    path.push(".");
    path.push(extension);
    path.into()
}

/// A generator that is part of Uncut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnGenerator {
    GptImage,
    Veo,
    Sound,
}

/// What the interface and the agent see of one.
pub struct About {
    pub id: &'static str,
    pub name: &'static str,
    pub provider: KeyProvider,
    pub model: &'static str,
    pub kind: GenerateKind,
    pub sizes: &'static [&'static str],
    pub seconds: &'static [f64],
    pub billing: &'static str,
}

impl OwnGenerator {
    pub const ALL: [Self; 3] = [Self::GptImage, Self::Veo, Self::Sound];

    pub fn with_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|one| one.about().id == id)
    }

    pub fn about(self) -> &'static About {
        match self {
            Self::GptImage => &openai::ABOUT,
            Self::Veo => &google::ABOUT,
            Self::Sound => &sound::ABOUT,
        }
    }

    /// What is wrong with the size or the length.
    pub fn problem(self, input: &Input) -> Option<String> {
        match self {
            Self::GptImage => openai::problem(input),
            Self::Veo => google::problem(input),
            Self::Sound => sound::problem(input),
        }
    }

    /// In dollars.
    pub fn estimate(self, input: &Input) -> f64 {
        match self {
            Self::GptImage => openai::estimate(input),
            Self::Veo => google::estimate(input),
            Self::Sound => sound::estimate(input),
        }
    }

    pub async fn generate(self, input: &Input, job: &Job<'_>) -> Result<Generated, String> {
        match self {
            Self::GptImage => openai::generate(input, job).await,
            Self::Veo => google::generate(input, job).await,
            Self::Sound => sound::generate(input, job).await,
        }
    }
}
