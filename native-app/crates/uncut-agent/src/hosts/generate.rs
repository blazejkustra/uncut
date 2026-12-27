use serde_json::{Map, Value};
use tokio_util::sync::CancellationToken;
use uncut_protocol::{Answer, CloneVoice, GenerateKind, VoiceInfo};

use super::Arrived;

/// Whose key a generation costs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Biller {
    /// "openai" for example.
    pub id: String,
    pub name: String,
    pub has_key: bool,
    /// "Needs your OpenAI key", in the words of the settings.
    pub needs_key: String,
}

/// A generation that can be made as it was asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct Priced {
    pub generator: String,
    pub kind: GenerateKind,
    pub seconds: Option<f64>,
    pub biller: Option<Biller>,
    /// In dollars.
    pub estimate: f64,
}

#[derive(Clone, Debug)]
pub struct MakeAsked {
    pub opening: u64,
    pub turn: String,
    /// Those of the tool.
    pub arguments: Map<String, Value>,
    pub work: CancellationToken,
}

#[derive(Clone, Debug)]
pub struct Generated {
    pub arrived: Arrived,
    pub model: String,
    /// In dollars.
    pub cost: f64,
}

/// Why there is nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotGenerated {
    pub message: String,
    /// A request that may cost something had gone out.
    pub may_have_cost: bool,
}

/// The services that make media on the user's own keys, and Uncut's own.
pub trait Generators: Send + Sync {
    /// Refused when the arguments are wrong.
    fn price(&self, arguments: Map<String, Value>) -> Answer<Priced>;
    /// Which services have a key.
    fn keys(&self) -> Answer<Vec<(String, bool)>>;
    /// The caller has asked the user before.
    fn make(&self, asked: MakeAsked) -> Answer<Result<Generated, NotGenerated>>;
    /// Those of the offline voiceover.
    fn voices(&self) -> Answer<Vec<VoiceInfo>>;
    /// The caller has asked the user before. `work` stops it.
    fn clone_voice(&self, asked: CloneVoice, work: CancellationToken) -> Answer<VoiceInfo>;
}
