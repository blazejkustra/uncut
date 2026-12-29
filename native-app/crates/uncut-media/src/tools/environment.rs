use std::ffi::OsString;

const SECRET_ENDINGS: [&str; 4] = ["_KEY", "_TOKEN", "_SECRET", "_PASSWORD"];
const SECRET_BEGINNINGS: [&str; 7] = [
    "ANTHROPIC_",
    "AWS_",
    "AZURE_",
    "GOOGLE_APPLICATION_",
    "GOOGLE_CLOUD_PROJECT",
    "CLOUDSDK_",
    "VERTEX_REGION_",
];
const ACCOUNT_VARIABLES: [&str; 5] = [
    "CLOUD_ML_REGION",
    "GCLOUD_PROJECT",
    "CLAUDE_CODE_SKIP_AWS_CRED_CACHE",
    "CLAUDE_CODE_AWS_CHAIN_RESOLVE_TIMEOUT_MS",
    "CLAUDE_CODE_API_KEY_HELPER_TTL_MS",
];
const CLOUD_SWITCHES: [&str; 4] = ["BEDROCK", "VERTEX", "FOUNDRY", "MANTLE"];

/// The environment for media tools: this program's, without sign-ins and anything that looks like
/// a secret (D277).
pub fn tool_environment(
    variables: impl IntoIterator<Item = (OsString, OsString)>,
) -> Vec<(OsString, OsString)> {
    let is_plain = |name: &OsString| name.to_str().is_none_or(|name| !is_private(name));
    variables
        .into_iter()
        .filter(|(name, _)| is_plain(name))
        .collect()
}

fn is_private(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    SECRET_ENDINGS.iter().any(|end| upper.ends_with(end))
        || SECRET_BEGINNINGS
            .iter()
            .any(|start| upper.starts_with(start))
        || ACCOUNT_VARIABLES.contains(&name)
        || is_cloud_switch(name)
}

fn is_cloud_switch(name: &str) -> bool {
    let rest = ["CLAUDE_CODE_USE_", "CLAUDE_CODE_SKIP_"]
        .iter()
        .find_map(|start| name.strip_prefix(start));
    let cloud = rest.map(|rest| rest.strip_suffix("_AUTH").unwrap_or(rest));
    cloud.is_some_and(|cloud| CLOUD_SWITCHES.contains(&cloud))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_and_sign_ins_stay_behind() {
        let names = [
            "PATH",
            "HOME",
            "OPENAI_API_KEY",
            "gh_token",
            "ANTHROPIC_BASE_URL",
            "AWS_REGION",
            "CLAUDE_CODE_USE_BEDROCK",
            "CLAUDE_CODE_SKIP_VERTEX_AUTH",
            "DB_PASSWORD",
            "KEYBOARD",
        ];
        let kept = tool_environment(names.map(|name| (name.into(), "x".into())));
        let kept: Vec<_> = kept
            .iter()
            .map(|(name, _)| name.to_str().unwrap())
            .collect();
        assert_eq!(kept, ["PATH", "HOME", "KEYBOARD"]);
    }
}
