//! Which variables the programs around the agent get. Every value here is made up.

use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;

use tempfile::TempDir;
use uncut_agent::environment::{Environment, Variables};

/// Every way to sign Claude Code in, with the clouds switched on.
const CLAUDE: [&str; 33] = [
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_BASE_URL",
    "ANTHROPIC_CUSTOM_HEADERS",
    "ANTHROPIC_PROFILE",
    "ANTHROPIC_IDENTITY_TOKEN_FILE",
    "ANTHROPIC_FEDERATION_RULE_ID",
    "ANTHROPIC_AWS_API_KEY",
    "ANTHROPIC_FOUNDRY_API_KEY",
    "ANTHROPIC_VERTEX_PROJECT_ID",
    "ANTHROPIC_GOOGLE_CLOUD_PROJECT",
    "CLAUDE_CODE_USE_GATEWAY",
    "CLAUDE_CODE_CUSTOM_OAUTH_URL",
    "CLAUDE_CODE_SKIP_GOOGLE_CREDENTIAL_CHECK",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "CLAUDE_CODE_OAUTH_REFRESH_TOKEN",
    "CLAUDE_CODE_OAUTH_SCOPES",
    "CLAUDE_CODE_CLIENT_CERT",
    "CLAUDE_CODE_CLIENT_KEY",
    "CLAUDE_CODE_CLIENT_KEY_PASSPHRASE",
    "CLAUDE_CODE_CERT_STORE",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_MANTLE",
    "CLAUDE_CODE_USE_VERTEX",
    "CLAUDE_CODE_USE_FOUNDRY",
    "CLAUDE_CODE_USE_ANTHROPIC_AWS",
    "CLAUDE_CODE_USE_ANTHROPIC_GOOGLE_CLOUD",
    "CLAUDE_CODE_SKIP_BEDROCK_AUTH",
    "CLAUDE_CODE_SKIP_ANTHROPIC_AWS_AUTH",
    "AWS_BEARER_TOKEN_BEDROCK",
    "AWS_PROFILE",
    "AZURE_CLIENT_SECRET",
    "GOOGLE_APPLICATION_CREDENTIALS",
];
const CODEX: [&str; 5] = [
    "CODEX_API_KEY",
    "CODEX_ACCESS_TOKEN",
    "OPENAI_API_KEY",
    "HOUSE_KEY",
    "HOUSE_TEAM",
];
const NOBODYS: [&str; 6] = [
    "ELEVENLABS_API_KEY",
    "FAL_KEY",
    "GITHUB_TOKEN",
    "MY_COMPANY_SECRET",
    "DATABASE_PASSWORD",
    "SIGNING_PASSPHRASE",
];

struct Computer {
    folder: TempDir,
}

impl Computer {
    /// Its login shell knows these variables.
    fn new(in_shell: &[&str]) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let known: String = in_shell
            .iter()
            .map(|it| format!("export {it}=1\n"))
            .collect();
        let shell = folder.path().join("shell");
        fs::write(&shell, format!("#!/bin/sh\n{known}eval \"$2\"\n")).unwrap();
        fs::set_permissions(&shell, fs::Permissions::from_mode(0o755)).unwrap();
        fs::create_dir(folder.path().join(".codex")).unwrap();
        let config = "[model_providers.house]\nenv_key = \"HOUSE_KEY\"\nenv_http_headers = { \"X-Team\" = \"HOUSE_TEAM\" }\n";
        fs::write(folder.path().join(".codex/config.toml"), config).unwrap();
        Self { folder }
    }

    fn environment(&self, own: &[&str]) -> Environment {
        let mut variables: Variables = own.iter().map(|name| (*name, "1")).collect();
        variables.set("HOME", self.folder.path());
        variables.set("PATH", "/usr/bin:/bin");
        variables.set("SHELL", self.folder.path().join("shell"));
        let environment = Environment::new(variables, "1.0.0");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(environment.ask_shell());
        environment
    }
}

/// No secrets, so others may have them too.
const CLAUDE_PLACES: [&str; 2] = ["CLOUD_ML_REGION", "CLOUDSDK_CONFIG"];
const CODEX_ADDRESS: &str = "OPENAI_BASE_URL";

fn all() -> Vec<&'static str> {
    [&CLAUDE[..], &CODEX, &NOBODYS].concat()
}

fn has_only(given: &Variables, wanted: &[&str]) {
    let given: BTreeSet<&str> = given.names().filter(|name| all().contains(name)).collect();
    let wanted: BTreeSet<&str> = wanted.iter().copied().collect();
    let missing: Vec<_> = wanted.difference(&given).collect();
    let extra: Vec<_> = given.difference(&wanted).collect();
    assert!(
        missing.is_empty() && extra.is_empty(),
        "missing {missing:?}, extra {extra:?}"
    );
}

#[test]
fn each_agent_gets_all_of_its_own_sign_ins_and_no_one_else_gets_any() {
    let everything = [all(), CLAUDE_PLACES.to_vec(), vec![CODEX_ADDRESS]].concat();
    for (in_shell, own) in [(&everything[..], &[][..]), (&[][..], &everything[..])] {
        let computer = Computer::new(in_shell);
        let environment = computer.environment(own);
        has_only(&environment.of_claude(), &CLAUDE);
        has_only(&environment.of_claude_session(), &CLAUDE);
        has_only(&environment.of_codex(), &CODEX);
        for name in CLAUDE_PLACES {
            assert!(environment.of_claude().get(name).is_some(), "no {name}");
        }
        assert!(environment.of_codex().get(CODEX_ADDRESS).is_some());
        has_only(&environment.of_plugins(), &[]);
    }
}

#[test]
fn the_way_to_the_network_reaches_an_agent_from_the_shell_and_from_claudes_settings() {
    let to_network = ["HTTPS_PROXY", "no_proxy", "NODE_EXTRA_CA_CERTS"];
    let gateway = "CLAUDE_CODE_ENABLE_GATEWAY_MODEL_DISCOVERY";
    let has = |given: &Variables| to_network.iter().all(|name| given.get(name).is_some());

    let in_shell = [&to_network[..], &[gateway]].concat();
    let environment = Computer::new(&in_shell).environment(&[]);
    let given = environment.of_claude();
    assert!(has(&given) && given.get(gateway).is_some(), "{given:?}");
    assert!(has(&environment.of_codex()));

    let computer = Computer::new(&[]);
    let settings = r#"{ "env": { "HTTPS_PROXY": "http://me:word@proxy.test:8080", "no_proxy": "localhost",
        "NODE_EXTRA_CA_CERTS": "/own.pem", "CLAUDE_CODE_ENABLE_GATEWAY_MODEL_DISCOVERY": "1",
        "GITHUB_TOKEN": "1" } }"#;
    fs::create_dir(computer.folder.path().join(".claude")).unwrap();
    fs::write(
        computer.folder.path().join(".claude/settings.json"),
        settings,
    )
    .unwrap();
    let given = computer.environment(&["HTTPS_PROXY"]).of_claude_session();
    assert!(has(&given) && given.get(gateway).is_some(), "{given:?}");
    assert_eq!(
        given.text("HTTPS_PROXY"),
        Some("http://me:word@proxy.test:8080")
    );
    assert!(given.get("GITHUB_TOKEN").is_none());
}

#[test]
fn a_cloud_that_claude_code_is_not_set_to_use_keeps_its_keys() {
    let own = [
        "ANTHROPIC_API_KEY",
        "AWS_SECRET_ACCESS_KEY",
        "GOOGLE_APPLICATION_CREDENTIALS",
    ];
    let computer = Computer::new(&own);
    let given = computer.environment(&own).of_claude();
    let names: Vec<_> = given.names().filter(|name| own.contains(name)).collect();
    assert_eq!(names, ["ANTHROPIC_API_KEY"]);
}

#[test]
fn a_plugin_gets_what_a_program_needs_and_nothing_else() {
    let needed = ["LANG", "TMPDIR", "USER", "HTTPS_PROXY", "no_proxy"];
    let kept = [
        "PGPASSWORD",
        "GITHUB_PAT",
        "DATABASE_URL",
        "MY_CREDENTIALS",
        "MYAPIKEY",
        "SENTRY_DSN",
        "SLACK_WEBHOOK_URL",
        "SSH_AUTH_SOCK",
        "NODE_OPTIONS",
        "UNCUT_HOME",
    ];
    let everything = [&needed[..], &kept].concat();
    let given = Computer::new(&kept).environment(&everything).of_plugins();
    let given: BTreeSet<&str> = given.names().collect();
    let all = needed.iter().chain(&["HOME", "PATH", "SHELL"]).copied();
    assert_eq!(given, all.collect());
}

#[test]
fn a_proxy_with_a_password_stays_away_from_plugins() {
    let given = |address: &str| {
        let mut own: Variables = [("HOME", "/"), ("SHELL", "/bin/sh")].into_iter().collect();
        own.set("https_proxy", address);
        let environment = Environment::new(own, "1.0.0");
        environment
            .of_plugins()
            .text("https_proxy")
            .map(str::to_string)
    };
    assert!(given("http://proxy.test:8080").is_some());
    assert_eq!(given("http://me:word@proxy.test:8080"), None);
    assert_eq!(given("me:word@proxy.test:8080"), None);
}
