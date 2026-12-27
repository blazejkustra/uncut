//! What a variable is, told from its name. Values are never looked at.

use crate::js::{patterns, patterns_in_any_case};

/// Claude Code's documented variables for a login token, a client certificate, a gateway and the
/// cloud providers. Everything named `ANTHROPIC_` is for it too.
const SIGN_IN: [&str; 20] = [
    "CLAUDE_CODE_OAUTH_TOKEN",
    "CLAUDE_CODE_OAUTH_REFRESH_TOKEN",
    "CLAUDE_CODE_OAUTH_SCOPES",
    "CLAUDE_CODE_CLIENT_CERT",
    "CLAUDE_CODE_CLIENT_KEY",
    "CLAUDE_CODE_CLIENT_KEY_PASSPHRASE",
    "CLAUDE_CODE_CERT_STORE",
    "CLAUDE_CODE_SKIP_AWS_CRED_CACHE",
    "CLAUDE_CODE_AWS_CHAIN_RESOLVE_TIMEOUT_MS",
    "CLAUDE_CODE_API_KEY_HELPER_TTL_MS",
    "CLAUDE_CODE_CUSTOM_HEADERS_HELPER_TTL_MS",
    "CLAUDE_CODE_DISABLE_AUTH_REFRESH_LOCK",
    "CLAUDE_CODE_GOOGLE_CREDENTIAL_HOSTS",
    "CLAUDE_CODE_PROXY_RESOLVES_HOSTS",
    "CLAUDE_GATEWAY_KEY_EXCHANGES",
    "CLAUDE_CODE_USE_GATEWAY",
    "CLAUDE_CODE_CUSTOM_OAUTH_URL",
    "CLAUDE_CODE_SKIP_GOOGLE_CREDENTIAL_CHECK",
    "CLAUDE_CODE_DISABLE_EXPERIMENTAL_BETAS",
    "CLAUDE_CODE_ENABLE_GATEWAY_MODEL_DISCOVERY",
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

const GOOGLE_CLOUD: [&str; 5] = [
    "CLOUD_ML_REGION",
    "GOOGLE_APPLICATION_CREDENTIALS",
    "GOOGLE_CLOUD_PROJECT",
    "GOOGLE_CLOUD_QUOTA_PROJECT",
    "GCLOUD_PROJECT",
];

patterns! {
    PROVIDER_SWITCH = r"^CLAUDE_CODE_(USE|SKIP)_(BEDROCK|VERTEX|FOUNDRY|MANTLE|ANTHROPIC_AWS|ANTHROPIC_GOOGLE_CLOUD)(_AUTH)?$";
}

patterns_in_any_case! {
    SECRET = r"(_KEY|_TOKEN|_SECRET|_PASSWORD|_PASSPHRASE)$";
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
    name.starts_with("ANTHROPIC_") || SIGN_IN.contains(&name) || PROVIDER_SWITCH.is_match(name)
}

/// A sign-in variable, or one of a cloud, which is one when Claude Code uses that cloud.
pub(super) fn may_sign_in(name: &str) -> bool {
    is_sign_in(name) || cloud(name).is_some()
}

pub(super) fn is_a_key(name: &str) -> bool {
    SERVICE_KEYS.contains(&name) || looks_secret(name)
}

fn looks_secret(name: &str) -> bool {
    SECRET.is_match(name) || CLOUD_SECRET.is_match(name)
}

/// What a plugin's program needs to run at all: where things are, the user's language, and which
/// certificates to believe.
const OF_PLUGINS: [&str; 13] = [
    "PATH",
    "HOME",
    "TMPDIR",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TZ",
    "USER",
    "LOGNAME",
    "SHELL",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "NODE_EXTRA_CA_CERTS",
];
const CERTIFICATES: [&str; 4] = [
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "NODE_EXTRA_CA_CERTS",
    "NODE_TLS_REJECT_UNAUTHORIZED",
];
const PROXIES: [&str; 4] = ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "NO_PROXY"];

pub(super) fn is_for_plugins(name: &str) -> bool {
    OF_PLUGINS.contains(&name) || is_proxy(name)
}

/// Programs read them in capitals and in small letters.
pub(super) fn is_proxy(name: &str) -> bool {
    PROXIES.contains(&name.to_ascii_uppercase().as_str())
}

/// What an agent needs to reach its service from the user's network at all.
pub(super) fn is_for_network(name: &str) -> bool {
    is_proxy(name) || CERTIFICATES.contains(&name)
}

/// Makes a `claude` believe that it runs inside another one.
pub(super) fn is_of_claude_code(name: &str) -> bool {
    name == "CLAUDECODE" || name.starts_with("CLAUDE_CODE_")
}
