//! Making sounds and pictures, and the keys of the services that do it.

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GenerateKind {
    Image,
    Video,
    Audio,
}

/// A service whose key the user can store.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeyProvider {
    OpenAi,
    Google,
    ElevenLabs,
    Freesound,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeyStorage {
    Keychain,
    /// Only the user can read it. Where there is no Keychain.
    File,
    /// Gone when Uncut quits.
    Memory,
}

/// Whether there is a key, never the key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyInfo {
    pub provider: KeyProvider,
    pub name: String,
    pub set: bool,
    pub storage: KeyStorage,
    pub used_by: Vec<String>,
    /// About the service's terms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// `Debug` leaves the key out.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetKey {
    pub provider: KeyProvider,
    pub key: String,
}

impl std::fmt::Debug for SetKey {
    fn fmt(&self, to: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        to.debug_struct("SetKey")
            .field("provider", &self.provider)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WhichKey {
    pub provider: KeyProvider,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GeneratorChoice {
    pub value: String,
    pub label: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GeneratorOptionKind {
    Choice,
    Toggle,
}

/// The value of an option.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum OptionValue {
    Toggle(bool),
    Choice(String),
}

/// Option values by option id.
pub type GenerateOptions = IndexMap<String, OptionValue>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneratorOption {
    pub id: String,
    pub label: String,
    #[serde(rename = "type")]
    pub kind: GeneratorOptionKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choices: Option<Vec<GeneratorChoice>>,
    /// The choices come from `generate.choices`, and `choices` is what to show without them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dynamic: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<OptionValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PriceUnit {
    /// Of the prompt.
    Character,
    Second,
}

/// Other prices for the values of one option.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PriceBy {
    pub option: String,
    pub usd: IndexMap<String, f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GeneratorPrice {
    pub unit: PriceUnit,
    pub usd: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<PriceBy>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GeneratorPlugin {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneratorInfo {
    pub id: String,
    pub name: String,
    pub kinds: Vec<GenerateKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<KeyProvider>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub ready: bool,
    /// Why it isn't ready.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs: Option<String>,
    /// The first is the default.
    pub sizes: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<Vec<f64>>,
    pub billing: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin: Option<GeneratorPlugin>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<Vec<GeneratorOption>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price: Option<GeneratorPrice>,
    /// What the prompt box is called.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<String>,
    /// In characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_prompt: Option<u32>,
    /// Runs on this computer without a key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GenerateRequest {
    pub generator: String,
    pub prompt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<GenerateKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<GenerateOptions>,
    /// A frame of the timeline to put it at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place_at: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GenerateStarted {
    pub job_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GenerateAt {
    pub job_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WhichChoices {
    pub generator: String,
    pub option: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GeneratePhase {
    Running,
    Importing,
    Done,
    Failed,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GenerateJob {
    pub id: String,
    pub project_dir: String,
    pub generator: String,
    pub kind: GenerateKind,
    pub prompt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<GenerateOptions>,
    pub phase: GeneratePhase,
    /// What it does right now, in words. Null once it is over.
    #[serde(default)]
    pub status: Option<String>,
    pub started_at: String,
    /// In dollars. The real cost once it is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimate: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place_at: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placed: Option<bool>,
}
