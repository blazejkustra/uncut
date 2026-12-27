//! What Uncut tells its makers, and whether it may.

use serde::{Deserialize, Serialize};

/// What decided about the usage data.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TelemetrySource {
    DoNotTrack,
    /// UNCUT_TELEMETRY.
    Env,
    Settings,
    #[default]
    Default,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TelemetryState {
    /// Counts and timings.
    pub enabled: bool,
    /// Reports of crashes. Only when the user said yes.
    pub crashes: bool,
    pub source: TelemetrySource,
    /// Whether this build has somewhere to send it to.
    pub configured: bool,
}

/// What isn't named stays as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetTelemetry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crashes: Option<bool>,
}

/// A crash of a client, without its words.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientCrash {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<String>,
}
