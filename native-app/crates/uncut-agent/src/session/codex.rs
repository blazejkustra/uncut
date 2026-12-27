//! `codex app-server`: JSON-RPC in lines. One for each chat, with Codex's conversation (a thread)
//! in it.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::str::Chars;

use serde_json::{Map, Value, json};
use uncut_compat::json::stringify;
use uncut_compat::text::trim;
use uncut_protocol::agent::AgentImage;

use crate::js::{head, text_at};
use crate::permissions::Access;

/// Marks a conversation of Codex among the saved ones.
pub const CONVERSATION: &str = "codex:";

/// Uncut's side of the connection.
#[derive(Debug, Default)]
pub struct Link {
    last_number: u64,
    asked: HashMap<u64, Asked>,
    pub thread: Option<String>,
    pub turn: Option<String>,
    /// Its items that have started and not ended.
    pub items: HashMap<String, Value>,
    /// When its full usage window opens again, in seconds since 1970.
    pub resets_at: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    Initialize,
    Resume,
    Start,
    /// To work on a message of this turn of Uncut.
    Turn(String),
    Interrupt,
}

impl Link {
    pub fn ask(&mut self, what: Asked, method: &str, params: Value) -> Value {
        self.last_number += 1;
        self.asked.insert(self.last_number, what);
        json!({ "id": self.last_number, "method": method, "params": params })
    }

    pub fn answered(&mut self, message: &Value) -> Option<Asked> {
        self.asked.remove(&message["id"].as_u64()?)
    }

    /// None when there is nothing to interrupt.
    pub fn interrupt(&mut self) -> Option<Value> {
        let params = json!({ "threadId": self.thread.as_ref()?, "turnId": self.turn.as_ref()? });
        Some(self.ask(Asked::Interrupt, "turn/interrupt", params))
    }
}

/// Look only reads in a sandbox and is never asked anything. Ask first is asked about every command
/// Codex doesn't trust, Auto only for what goes beyond the project.
fn policy(access: Access) -> (&'static str, &'static str) {
    match access {
        Access::Look => ("read-only", "never"),
        Access::Ask => ("workspace-write", "untrusted"),
        Access::Auto => ("workspace-write", "on-request"),
    }
}

/// What the program is started with. Codex trusts the folder of a conversation that may write, and
/// then runs what the `.codex/config.toml` of the project and of the folders around it name. This
/// counts more than such trust and isn't kept.
pub fn arguments(project: &Path) -> [String; 3] {
    let real = project.canonicalize();
    let folders = project
        .ancestors()
        .chain(real.iter().flat_map(|it| it.ancestors()));
    let names: BTreeSet<_> = folders.map(|it| it.display().to_string()).collect();
    let untrusted = names
        .into_iter()
        .map(|name| format!("{}={{trust_level=\"untrusted\"}}", stringify(&name.into())));
    let untrusted: Vec<_> = untrusted.collect();
    let projects = format!("projects={{{}}}", untrusted.join(","));
    ["app-server".to_string(), "-c".to_string(), projects]
}

/// What a conversation is started or resumed with.
pub fn thread(
    folder: &str,
    access: Access,
    model: Option<&str>,
    prompt: &str,
    tools: Value,
) -> Map<String, Value> {
    let (sandbox, approval) = policy(access);
    let mut thread = Map::new();
    let mut put = |key: &str, value: Value| thread.insert(key.to_string(), value);
    put("cwd", folder.into());
    put("sandbox", sandbox.into());
    put("approvalPolicy", approval.into());
    if let Some(model) = model {
        put("model", model.into());
    }
    put("developerInstructions", prompt.into());
    put("config", tools);
    thread
}

pub fn message(text: &str, images: &[AgentImage]) -> Value {
    let images = images.iter().map(|image| {
        let address = format!("data:{};base64,{}", image.mime_type.name(), image.data);
        json!({ "type": "image", "url": address })
    });
    let text = json!({ "type": "text", "text": text, "text_elements": [] });
    images.chain([text]).collect()
}

const SHELLS: [&str; 6] = [
    "/bin/sh",
    "/bin/bash",
    "/bin/zsh",
    "/usr/bin/sh",
    "/usr/bin/bash",
    "/usr/bin/zsh",
];

/// The shell that Codex runs commands with: one of the system, or the user's own. Another program of
/// such a name can be anything.
#[derive(Clone, Debug, Default)]
pub struct LoginShell(Option<String>);

impl LoginShell {
    /// `named` is what $SHELL says.
    pub fn of(named: Option<&str>) -> Self {
        let is_known = |shell: &&str| {
            let name = shell.rsplit('/').next();
            shell.starts_with('/') && name.is_some_and(|it| ["sh", "bash", "zsh"].contains(&it))
        };
        Self(named.filter(is_known).map(str::to_string))
    }

    fn is(&self, program: &str) -> bool {
        SHELLS.contains(&program) || self.0.as_deref() == Some(program)
    }

    /// Without the login shell that Codex puts around it. A line that is more than such a call stays
    /// whole.
    pub fn command(&self, command: &Value) -> String {
        let command = trim(command.as_str().unwrap_or_default());
        let words = plain_words(command).unwrap_or_default();
        match words.as_slice() {
            [shell, option, line] if self.is(shell) && ["-c", "-lc"].contains(&option.as_str()) => {
                line.clone()
            }
            _ => command.to_string(),
        }
    }
}

/// The words of a line in which quotes and `\` are the only signs that mean something to a shell.
fn plain_words(line: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut signs = line.chars();
    while let Some(sign) = signs.next() {
        match sign {
            ' ' | '\t' => words.extend(word.take()),
            '\'' => {
                let word = word.get_or_insert_default();
                until_quote(&mut signs, word)?;
            }
            '"' => {
                let word = word.get_or_insert_default();
                until_double_quote(&mut signs, word)?;
            }
            '\\' => {
                let next = signs.next().filter(|next| *next != '\n')?;
                word.get_or_insert_default().push(next);
            }
            sign if is_plain_sign(sign) => word.get_or_insert_default().push(sign),
            _ => return None,
        }
    }
    words.extend(word);
    Some(words)
}

fn is_plain_sign(sign: char) -> bool {
    sign.is_ascii_alphanumeric() || "-_./,:=+@%".contains(sign)
}

fn until_quote(signs: &mut Chars, word: &mut String) -> Option<()> {
    loop {
        match signs.next()? {
            '\'' => return Some(()),
            sign => word.push(sign),
        }
    }
}

fn until_double_quote(signs: &mut Chars, word: &mut String) -> Option<()> {
    loop {
        match signs.next()? {
            '"' => return Some(()),
            '$' | '`' => return None,
            '\\' => match signs.next()? {
                '\n' => {}
                next @ ('$' | '`' | '"' | '\\') => word.push(next),
                next => word.extend(['\\', next]),
            },
            sign => word.push(sign),
        }
    }
}

/// The folder a command runs in, as Codex says it with the question or with the step.
pub fn folder(question: &Value, item: Option<&Value>) -> Option<String> {
    let cwd_of = |value: &Value| value["cwd"].as_str().map(str::to_string);
    cwd_of(question).or_else(|| item.and_then(cwd_of))
}

/// What Codex asks for beside running a command.
pub fn wants(question: &Value) -> Option<String> {
    let network = &question["networkApprovalContext"];
    let more = &question["additionalPermissions"];
    let network = (!network.is_null()).then(|| match network["host"].as_str() {
        Some(host) => format!("It asks to reach {host} over the network."),
        None => "It asks for the network.".to_string(),
    });
    let more = (!more.is_null())
        .then(|| format!("It asks for more rights: {}.", head(&more.to_string(), 500)));
    let wants: Vec<String> = network.into_iter().chain(more).collect();
    (!wants.is_empty()).then(|| wants.join(" "))
}

/// The files a change of Codex touches, each once: those it changes and where it moves them.
pub fn changed_files(change: &Value) -> Vec<String> {
    let mut files: Vec<String> = Vec::new();
    for file in change["changes"].as_array().into_iter().flatten() {
        let paths = [
            &file["path"],
            &file["kind"]["move_path"],
            &file["move_path"],
        ];
        for path in paths.into_iter().filter_map(Value::as_str) {
            if !files.iter().any(|known| known == path) {
                files.push(path.to_string());
            }
        }
    }
    files
}

/// An item as a step with a tool, named as Claude Code names it. None for what is no step.
pub fn as_step(item: &Value, shell: &LoginShell) -> Option<(String, Value)> {
    Some(match text_at(item, "type") {
        "mcpToolCall" => {
            let (server, tool) = (text_at(item, "server"), text_at(item, "tool"));
            let arguments = item["arguments"]
                .is_object()
                .then(|| item["arguments"].clone());
            let tool = match server == "uncut" {
                true => tool.to_string(),
                false => format!("{server}:{tool}"),
            };
            (tool, arguments.unwrap_or_else(|| json!({})))
        }
        "commandExecution" => (
            "Bash".to_string(),
            json!({ "command": shell.command(&item["command"]) }),
        ),
        "fileChange" => {
            let input = match changed_files(item).first() {
                Some(file) => json!({ "file_path": file }),
                None => json!({}),
            };
            ("Edit".to_string(), input)
        }
        "webSearch" => (
            "WebSearch".to_string(),
            json!({ "query": text_at(item, "query") }),
        ),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shell_around_a_command_goes() {
        let inner = |text: &str| LoginShell::default().command(&text.into());
        assert_eq!(inner("/bin/zsh -lc 'ls media'"), "ls media");
        assert_eq!(inner("/bin/bash -c \"rm -rf x\""), "rm -rf x");
        assert_eq!(inner("/bin/sh -c ls"), "ls");
        assert_eq!(inner("ls -c 'x'"), "ls -c 'x'");
        assert_eq!(
            inner(r#"/bin/zsh -lc "cat \"a b\" 'c'""#),
            r#"cat "a b" 'c'"#
        );
        assert_eq!(inner(r#"/bin/zsh -lc 'cat '"'"'a'"'"''"#), "cat 'a'");
    }

    #[test]
    fn a_line_that_is_more_than_a_shells_call_stays_whole() {
        for line in [
            "/bin/zsh -lc ls; rm x",
            "/bin/sh -c 'ls' 'rm x'",
            "/bin/sh -c 'ls' && /bin/sh -c 'rm x'",
            "/bin/sh -c 'ls",
            "/bin/sh -c \"ls $(rm x)\"",
            "/bin/sh -c ls\nrm x",
            "/bin/sh -c ls # 'x'",
            "/bin/sh -xc 'ls'",
        ] {
            assert_eq!(LoginShell::default().command(&line.into()), line);
        }
    }

    #[test]
    fn only_a_shell_of_the_system_or_of_the_user_is_one() {
        let own = LoginShell::of(Some("/opt/homebrew/bin/zsh"));
        let line = |shell: &str| Value::from(format!("{shell} -lc 'cat notes.md'"));
        for shell in ["/bin/zsh", "/bin/bash", "/opt/homebrew/bin/zsh"] {
            assert_eq!(own.command(&line(shell)), "cat notes.md", "{shell}");
        }
        for shell in [
            "zsh",
            "./bash",
            "graphics/zsh",
            "/p/graphics/zsh",
            "/bin/../p/sh",
        ] {
            assert_eq!(own.command(&line(shell)), line(shell), "{shell}");
        }
        for named in ["zsh", "graphics/zsh", "/bin/fish", "/usr/bin/env"] {
            let own = LoginShell::of(Some(named));
            assert_eq!(own.command(&line(named)), line(named), "{named}");
        }
    }

    #[test]
    fn a_project_and_every_folder_around_it_are_untrusted() {
        let root = tempfile::tempdir().unwrap();
        let real = root.path().canonicalize().unwrap();
        let project = real.join("a \"b\".uncut");
        let link = real.join("link");
        std::fs::create_dir(&project).unwrap();
        std::os::unix::fs::symlink(&project, &link).unwrap();
        let [server, option, trust] = arguments(&link);
        assert_eq!([server.as_str(), &option], ["app-server", "-c"]);
        for folder in [Path::new("/"), &real, &link] {
            let entry = format!("\"{}\"={{trust_level=\"untrusted\"}}", folder.display());
            assert!(trust.contains(&entry), "{entry} isn't in {trust}");
        }
        assert!(
            trust.contains(r#"/a \"b\".uncut"={trust_level="untrusted"}"#),
            "{trust}"
        );
    }

    #[test]
    fn a_change_touches_the_place_it_moves_a_file_to() {
        let moved = json!({ "changes": [
            { "path": "a", "kind": { "type": "update", "move_path": "b" } },
            { "path": "a", "move_path": "c" },
            { "path": "d", "kind": { "type": "add" } },
        ] });
        assert_eq!(changed_files(&moved), ["a", "b", "c", "d"]);
    }

    #[test]
    fn what_a_command_asks_for_beside_running_is_told() {
        assert_eq!(wants(&json!({ "networkApprovalContext": null })), None);
        let network = json!({ "networkApprovalContext": { "host": "x.test" } });
        assert_eq!(
            wants(&network).unwrap(),
            "It asks to reach x.test over the network."
        );
        let more = json!({ "additionalPermissions": { "network": true } });
        assert!(wants(&more).unwrap().contains("network"));
    }

    #[test]
    fn nothing_is_interrupted_before_a_turn_has_started() {
        let mut link = Link::default();
        assert_eq!(link.interrupt(), None);
        (link.thread, link.turn) = (Some("t".into()), Some("u".into()));
        let message = link.interrupt().unwrap();
        assert_eq!(message["params"], json!({ "threadId": "t", "turnId": "u" }));
        assert_eq!(link.answered(&json!({ "id": 1 })), Some(Asked::Interrupt));
        assert_eq!(link.answered(&json!({ "id": 1 })), None);
    }
}
