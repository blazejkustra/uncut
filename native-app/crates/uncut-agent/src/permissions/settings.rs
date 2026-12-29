//! What Claude Code is told to refuse and to ask Uncut about, in the `--settings` of a session.

use regex::{Captures, Regex};
use serde_json::{Value, json};
use std::sync::LazyLock;

use super::access::Access;

const SECRET_FOLDERS: [&str; 9] = [
    ".ssh",
    ".aws",
    ".gnupg",
    ".config/gh",
    ".config/gcloud",
    ".kube",
    ".docker",
    "Library/Keychains",
    ".password-store",
];
/// Claude Code's own configuration has copies next to it.
const SECRET_FILES: [(&str, &str); 5] = [
    (".netrc", ".netrc"),
    (".npmrc", ".npmrc"),
    (".git-credentials", ".git-credentials"),
    (".claude.json", ".claude.json*"),
    (".pypirc", ".pypirc"),
];
const REFUSED_COMMANDS: [&str; 22] = [
    "rm",
    "rmdir",
    "shred",
    "sudo",
    "su",
    "doas",
    "git push",
    "scp",
    "sftp",
    "ssh",
    "nc",
    "ncat",
    "telnet",
    "dd",
    "mkfs",
    "diskutil",
    "launchctl",
    "osascript",
    "chown",
    "crontab",
    "defaults write",
    "security",
];
/// Reads and commands in Claude Code's folder come to Uncut, which lets this project's saved output
/// be read and refuses the rest.
const CLAUDE_ASKS: [&str; 6] = [
    "Read(~/.claude/**)",
    "Bash(*/.claude/*)",
    "Bash(*/.claude)",
    "Bash(*~/.claude*)",
    "Bash(*.claude/*)",
    "Bash(*.claude)",
];
const UPLOAD_OPTIONS: [&str; 7] = [
    " -d ",
    " --data",
    " -F ",
    " --form",
    " -T ",
    " --upload-file",
    " --json",
];
const OWN_FILE_ASKS: [&str; 4] = [
    "Bash(*project.json*)",
    "Bash(*history.db*)",
    "Bash(*brand/active.json*)",
    "Bash(*agent/turns*)",
];
/// In Auto these would go to Claude Code's own judgement and never reach Uncut.
const AUTO_ASKS: [&str; 8] = [
    "Edit",
    "Write",
    "NotebookEdit",
    "Read",
    "Glob",
    "Grep",
    "WebFetch",
    "WebSearch",
];
/// Other programs run what such files in the project say. Reads of them are let through by Uncut.
const HIDDEN_ASKS: [&str; 11] = [
    "Bash(*.git/*)",
    "Bash(*.git *)",
    "Bash(*.git)",
    "Bash(*.codex*)",
    "Bash(*.agents*)",
    "Bash(*.mcp.json*)",
    "Bash(*.envrc*)",
    "Bash(*.vscode*)",
    "Bash(*.idea*)",
    "Bash(*.husky*)",
    "Bash(*.gitattributes*)",
];
const OWN_FILES: [&str; 4] = [
    "project.json",
    "history.db*",
    "agent/**",
    "brand/active.json",
];
const WORD_ENDS: [&str; 4] = ["/", " ", "\"", "'"];

const KEPT_IN_SUMMARY: &str = "echo 'Keep word for word: every direction, taste note and rejection from the user, which fixes they refused or asked for twice, the graphic file names and item ids in progress, and the open review defects.'";
const AFTER_SUMMARY: &str = "echo 'The conversation was just summarised. Before going on, call plan_read and brand_read, follow the messages of the user that plan_read lists word for word, and read the graphic you are working on again.'";

/// AskUserQuestion needs a host that fills in the answers. `ask_user` is Uncut's question card.
pub const NEVER_ALLOWED: &str = "AskUserQuestion";
pub const NOT_IN_LOOK: [&str; 5] = ["Bash", "Write", "Edit", "MultiEdit", "NotebookEdit"];

static BASH_SIGNS: LazyLock<Regex> = LazyLock::new(|| crate::js::pattern(r"[\\*]"));
static GLOB_SIGNS: LazyLock<Regex> = LazyLock::new(|| crate::js::pattern(r"[\\*?\[\]{}!]"));

fn escaped(path: &str, signs: &Regex) -> String {
    let escape = |sign: &Captures| format!("\\{}", &sign[0]);
    signs.replace_all(path, escape).into_owned()
}

/// A path as a piece of a rule for commands.
fn in_bash(path: &str) -> String {
    escaped(path, &BASH_SIGNS)
}

/// A path as a piece of a rule for files.
fn in_glob(path: &str) -> String {
    escaped(path, &GLOB_SIGNS)
}

/// The folders a session's settings are about.
#[derive(Clone, Copy, Debug, Default)]
pub struct Folders<'a> {
    /// The project, as opened and without links.
    pub projects: &'a [String],
    /// Uncut's own data.
    pub data: Option<&'a str>,
    /// Claude Code's folder where CLAUDE_CONFIG_DIR moved it.
    pub claude: &'a [String],
}

fn without_slashes(folder: &str) -> &str {
    folder.trim_end_matches('/')
}

/// Every command that names the folder, but not one that starts with its name.
fn commands_naming(folder: &str) -> Vec<String> {
    let folder = in_bash(folder);
    let ends = WORD_ENDS.iter().map(|end| format!("Bash(*{folder}{end}*)"));
    ends.chain([format!("Bash(*{folder})")]).collect()
}

/// Secrets can't be read, changed or named in a command, whatever the access.
pub fn refusals(folders: Folders) -> Vec<String> {
    let mut rules = Vec::new();
    for folder in SECRET_FOLDERS {
        rules.extend(["Read", "Edit"].map(|tool| format!("{tool}(~/{folder}/**)")));
        rules.extend([
            format!("Bash(*/{folder}/*)"),
            format!("Bash(*/{folder})"),
            format!("Bash(*~/{folder}*)"),
        ]);
    }
    rules.push("Edit(~/.claude/**)".to_string());
    for folder in folders.claude {
        let folder = in_glob(without_slashes(folder));
        rules.push(format!("Edit(/{folder}/**)"));
        rules.push(format!("Read(/{folder}/.claude.json*)"));
    }
    for (file, pattern) in SECRET_FILES {
        rules.extend(["Read", "Edit"].map(|tool| format!("{tool}(~/{pattern})")));
        rules.push(format!("Bash(*{file}*)"));
    }
    for tool in ["Read", "Edit"] {
        rules.push(format!("{tool}(//**/.env)"));
        rules.push(format!("{tool}(//**/.env.*)"));
    }
    rules.extend(["Bash(* .env*)", "Bash(*/.env*)"].map(str::to_string));
    rules.extend(["@", "=", "<", "\"", "'"].map(|before| format!("Bash(*{before}.env*)")));
    rules.extend(REFUSED_COMMANDS.map(|command| format!("Bash({command}:*)")));
    rules.push("Edit(~/Library/Application Support/**)".to_string());
    if let Some(data) = folders.data {
        let data = in_glob(without_slashes(data));
        rules.push(format!("Edit(/{data}/**)"));
        rules.push(format!("Read(/{data}/server-token)"));
        rules.push("Bash(*server-token*)".to_string());
    }
    rules
}

fn own_file_refusals(projects: &[String]) -> Vec<String> {
    let mut seen: Vec<&String> = Vec::new();
    for project in projects {
        if !seen.contains(&project) {
            seen.push(project);
        }
    }
    let rules_of = |project: &String| {
        let project = in_glob(without_slashes(project));
        OWN_FILES.map(|file| format!("Edit(/{project}/{file})"))
    };
    seen.into_iter().flat_map(rules_of).collect()
}

fn upload_asks() -> impl Iterator<Item = String> {
    UPLOAD_OPTIONS
        .iter()
        .map(|option| format!("Bash(curl*{option}*)"))
}

fn app_data_asks(folders: Folders) -> Vec<String> {
    let mut rules = vec![
        "Bash(*Application Support*)".to_string(),
        "Bash(*Application\\ Support*)".to_string(),
    ];
    rules.extend(CLAUDE_ASKS.map(str::to_string));
    for folder in folders.claude {
        let folder = without_slashes(folder);
        rules.push(format!("Read(/{}/**)", in_glob(folder)));
        rules.extend(commands_naming(folder));
    }
    let data = folders.data.map(without_slashes).unwrap_or_default();
    let is_in_app_support = format!("{data}/").contains("/Library/Application Support/");
    if !data.is_empty() && !is_in_app_support {
        rules.extend(commands_naming(data));
    }
    rules
}

fn hook(command: &str) -> Value {
    json!([{ "type": "command", "command": command }])
}

/// The `--settings` of a session. Skills of the user don't run shell lines of their own, which would
/// go past the approvals.
pub fn session_settings(access: Access, folders: Folders) -> Value {
    let mut deny = refusals(folders);
    let mut ask: Vec<String> = Vec::new();
    if access == Access::Auto {
        deny.extend(own_file_refusals(folders.projects));
        ask.extend(AUTO_ASKS.map(str::to_string));
    }
    ask.extend(upload_asks());
    ask.extend(app_data_asks(folders));
    if access == Access::Auto {
        ask.extend(OWN_FILE_ASKS.map(str::to_string));
        ask.extend(HIDDEN_ASKS.map(str::to_string));
    }
    json!({
        "disableSkillShellExecution": true,
        "hooks": {
            "PreCompact": [{ "hooks": hook(KEPT_IN_SUMMARY) }],
            "SessionStart": [{ "matcher": "compact", "hooks": hook(AFTER_SUMMARY) }],
        },
        "permissions": { "deny": deny, "ask": ask },
    })
}
