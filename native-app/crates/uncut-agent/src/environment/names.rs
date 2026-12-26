//! What a variable is, told from its name. Values are never looked at.

use crate::js::{patterns, patterns_in_any_case};

/// Claude Code's documented sign-in variables: a login token, an Anthropic API key or gateway, and
/// the settings of the cloud providers on Anthropic's side.
const SIGN_IN: [&str; 25] = [
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_BASE_URL",
    "ANTHROPIC_CUSTOM_HEADERS",
    "ANTHROPIC_MODEL",
    "ANTHROPIC_DEFAULT_MODEL",
    "ANTHROPIC_DEFAULT_OPUS_MODEL",
    "ANTHROPIC_DEFAULT_SONNET_MODEL",
    "ANTHROPIC_DEFAULT_HAIKU_MODEL",
    "ANTHROPIC_SMALL_FAST_MODEL",
    "ANTHROPIC_SMALL_FAST_MODEL_AWS_REGION",
    "ANTHROPIC_BEDROCK_BASE_URL",
    "ANTHROPIC_BEDROCK_MANTLE_BASE_URL",
    "ANTHROPIC_BEDROCK_REGION_PREFIX",
    "ANTHROPIC_BEDROCK_SERVICE_TIER",
    "ANTHROPIC_VERTEX_PROJECT_ID",
    "ANTHROPIC_VERTEX_BASE_URL",
    "ANTHROPIC_FOUNDRY_API_KEY",
    "ANTHROPIC_FOUNDRY_AUTH_TOKEN",
    "ANTHROPIC_FOUNDRY_RESOURCE",
    "ANTHROPIC_FOUNDRY_BASE_URL",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "CLAUDE_CODE_SKIP_AWS_CRED_CACHE",
    "CLAUDE_CODE_AWS_CHAIN_RESOLVE_TIMEOUT_MS",
    "CLAUDE_CODE_API_KEY_HELPER_TTL_MS",
];

/// Keys of paid services.
const SERVICE_KEYS: [&str; 10] = [
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "OPENAI_API_KEY",
    "GOOGLE_API_KEY",
    "GEMINI_API_KEY",
    "ELEVENLABS_API_KEY",
    "FREESOUND_API_KEY",
    "FAL_KEY",
    "REPLICATE_API_TOKEN",
    "HF_TOKEN",
];

const GOOGLE_CLOUD: [&str; 4] = [
    "CLOUD_ML_REGION",
    "GOOGLE_APPLICATION_CREDENTIALS",
    "GOOGLE_CLOUD_PROJECT",
    "GCLOUD_PROJECT",
];

/// What Codex signs in and finds its settings with.
pub(super) const CODEX: [&str; 4] = [
    "CODEX_HOME",
    "CODEX_API_KEY",
    "OPENAI_API_KEY",
    "OPENAI_BASE_URL",
];

patterns! {
    PROVIDER_SWITCH = r"^CLAUDE_CODE_(USE|SKIP)_(BEDROCK|VERTEX|FOUNDRY|MANTLE)(_AUTH)?$";
}

patterns_in_any_case! {
    SECRET = r"(_KEY|_TOKEN|_SECRET|_PASSWORD)$";
    CLOUD_SECRET = r"^(AWS|AZURE|GOOGLE_APPLICATION)_";
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Cloud {
    Amazon,
    Google,
    Microsoft,
}

/// The cloud a variable belongs to: its credentials, regions and settings.
pub(super) fn cloud(name: &str) -> Option<Cloud> {
    if name.starts_with("AWS_") {
        return Some(Cloud::Amazon);
    }
    if name.starts_with("AZURE_") {
        return Some(Cloud::Microsoft);
    }
    let is_google = GOOGLE_CLOUD.contains(&name)
        || name.starts_with("VERTEX_REGION_")
        || name.starts_with("CLOUDSDK_");
    is_google.then_some(Cloud::Google)
}

pub(super) fn is_sign_in(name: &str) -> bool {
    SIGN_IN.contains(&name) || PROVIDER_SWITCH.is_match(name)
}

/// A sign-in variable, or one of a cloud, which is one when Claude Code uses that cloud.
pub(super) fn may_sign_in(name: &str) -> bool {
    is_sign_in(name) || cloud(name).is_some()
}

pub(super) fn is_service_key(name: &str) -> bool {
    SERVICE_KEYS.contains(&name)
}

pub(super) fn looks_secret(name: &str) -> bool {
    SECRET.is_match(name) || CLOUD_SECRET.is_match(name)
}

/// Makes a `claude` believe that it runs inside another one.
pub(super) fn is_of_claude_code(name: &str) -> bool {
    name == "CLAUDECODE" || name.starts_with("CLAUDE_CODE_")
}
