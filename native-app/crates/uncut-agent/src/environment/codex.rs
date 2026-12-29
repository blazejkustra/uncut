//! What signs Codex in: its own variables, and those that the user's `config.toml` names.

use std::fs;
use std::path::PathBuf;

use super::Variables;
use super::names::{Cloud, cloud, is_for_network};
use crate::js::patterns;

/// What Codex signs in and finds its settings with.
const NAMES: [&str; 8] = [
    "CODEX_HOME",
    "CODEX_API_KEY",
    "CODEX_ACCESS_TOKEN",
    "CODEX_CA_CERTIFICATE",
    "OPENAI_API_KEY",
    "OPENAI_BASE_URL",
    "OPENAI_ORGANIZATION",
    "OPENAI_PROJECT",
];
const LARGEST: u64 = 1024 * 1024;

patterns! {
    COMMENT = r"(?m)^[ \t]*#.*$";
    KEY_NAME = r#"\benv_key[ \t]*=[ \t]*["']([A-Za-z_][A-Za-z0-9_]*)["']"#;
    HEADERS = r"(?s)\benv_http_headers[ \t]*=[ \t]*\{(.*?)\}|\[[^\]\n]*\.env_http_headers\][^\n]*\n([^\[]*)";
    HEADER_NAME = r#"=[ \t]*["']([A-Za-z_][A-Za-z0-9_]*)["']"#;
    BEDROCK = r#"["'.]amazon-bedrock\b"#;
}

/// `all` is the environment that Codex would have in a terminal.
pub(super) fn sign_in(all: &Variables) -> Variables {
    let config = config(all);
    let named = names_in(&config);
    let is_on_amazon = BEDROCK.is_match(&config);
    let mut found = all.only(|name| {
        NAMES.contains(&name)
            || is_for_network(name)
            || named.iter().any(|known| known == name)
            || (is_on_amazon && cloud(name) == Some(Cloud::Amazon))
    });
    found.0.retain(|_, value| !value.is_empty());
    found
}

/// The variables that the user's `config.toml` takes keys and headers from.
pub(super) fn named(all: &Variables) -> Vec<String> {
    names_in(&config(all))
}

/// Without its comments. Empty when it can't be read.
fn config(all: &Variables) -> String {
    let folder = all.text("CODEX_HOME").map(PathBuf::from);
    let folder = folder.unwrap_or_else(|| all.home().join(".codex"));
    let file = folder.join("config.toml");
    let is_readable = fs::metadata(&file).is_ok_and(|it| it.is_file() && it.len() <= LARGEST);
    let config = is_readable
        .then(|| fs::read_to_string(&file).ok())
        .flatten();
    COMMENT
        .replace_all(&config.unwrap_or_default(), "")
        .into_owned()
}

/// The variables that a provider of the user's takes its key and its headers from.
fn names_in(config: &str) -> Vec<String> {
    let keys = KEY_NAME.captures_iter(config).map(|key| key[1].to_string());
    let headers = HEADERS.captures_iter(config).flat_map(|headers| {
        let headers = headers
            .get(1)
            .or(headers.get(2))
            .map_or("", |it| it.as_str());
        let names = HEADER_NAME.captures_iter(headers);
        names.map(|name| name[1].to_string()).collect::<Vec<_>>()
    });
    keys.chain(headers).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_provider_of_the_users_names_its_own_variables() {
        let config = r#"
model_provider = "house"
# env_key = "OLD"
[model_providers.house]
env_key = "HOUSE"
env_http_headers = { "X-Team" = "TEAM_VALUE", "X-Other" = 'OTHER' }
[model_providers.second.env_http_headers]
"X-More" = "MORE"
[mcp_servers.x]
command = "NOT_THIS"
"#;
        let config = COMMENT.replace_all(config, "");
        assert_eq!(names_in(&config), ["HOUSE", "TEAM_VALUE", "OTHER", "MORE"]);
    }

    #[test]
    fn only_what_signs_codex_in_is_taken() {
        let folder = tempfile::tempdir().unwrap();
        let home = folder.path().display().to_string();
        let all = |extra: &[(&str, &str)]| -> Variables {
            let own = [
                ("CODEX_HOME", home.as_str()),
                ("AWS_PROFILE", "a"),
                ("HOUSE", "1"),
            ];
            own.iter().chain(extra).copied().collect()
        };
        let names = |variables: Variables| {
            let found = sign_in(&variables);
            found.names().map(str::to_string).collect::<Vec<_>>()
        };
        let given = [
            ("OPENAI_API_KEY", "1"),
            ("CODEX_API_KEY", ""),
            ("GITHUB_TOKEN", "1"),
        ];
        assert_eq!(names(all(&given)), ["CODEX_HOME", "OPENAI_API_KEY"]);
        let config = "model_provider = \"amazon-bedrock\"\n[model_providers.a]\nenv_key='HOUSE'\n";
        fs::write(folder.path().join("config.toml"), config).unwrap();
        assert_eq!(names(all(&[])), ["AWS_PROFILE", "CODEX_HOME", "HOUSE"]);
    }
}
