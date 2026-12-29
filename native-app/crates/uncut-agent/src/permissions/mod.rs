//! What the agent's own tools may do: a tool of Claude Code or Codex is allowed, refused or shown to
//! the user on a card. Uncut's tools have rules of their own.

mod access;
mod commands;
pub(crate) mod paths;
mod settings;
pub mod shell;
mod web;

use std::collections::HashSet;

use serde_json::{Map, Value};
use uncut_compat::json::stringify;
use uncut_compat::text::{trim, utf16_len};

pub use access::Access;
pub use paths::{
    Disk, FileKind, NamedFolder, RealDisk, Reference, absolute, claude_folders, expand_home,
    inside, is_owned, named_folders, real, real_as_written, reference, root_problem, shown,
};
use paths::{has_claude_folder, is_hidden};
pub use settings::{Folders, NEVER_ALLOWED, NOT_IN_LOOK, session_settings};
pub use web::{address_problem, hide_secrets, secretish};

use crate::js::{head, text_at};
use crate::posix;

const SHOWN_TARGET: usize = 2000;
const LONGEST_SEARCH: usize = 200;

/// They touch neither the disk nor the network. Skill isn't one: Claude Code asks for it only when
/// the skill wants tools or hooks.
const SAFE_TOOLS: [&str; 10] = [
    "TodoWrite",
    "TodoRead",
    "Task",
    "Agent",
    "BashOutput",
    "KillShell",
    "KillBash",
    "ExitPlanMode",
    "EnterPlanMode",
    "ToolSearch",
];
const READ_TOOLS: [&str; 5] = ["Read", "Glob", "Grep", "LS", "NotebookRead"];
const WRITE_TOOLS: [&str; 4] = ["Write", "Edit", "MultiEdit", "NotebookEdit"];

pub const SPEECH_REFUSAL: &str = "Not done: Uncut's speech models in its data folder are for Uncut's own transcription, so there is no whisper to find or run by hand. transcript_read gives a clip's words with their times (Uncut transcribes it first when needed), transcript_edit cuts by words and captions_make makes captions.";

/// Why Auto asks about a write in the project.
const HIDDEN: &str = "Its name or its folder starts with a dot: git, editors and other programs read settings from such files and may run what they say.";

#[derive(Clone, Debug, PartialEq)]
pub enum Decision {
    Allow {
        /// What runs instead of what was asked.
        input: Option<Value>,
    },
    Deny(String),
    Ask(Card),
}

/// What the user is asked.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Card {
    pub title: String,
    /// The command or the path.
    pub target: String,
    pub why: Option<String>,
    /// What "Always for this session" remembers. None: it can't be given for good.
    pub grant: Option<String>,
    /// What the answer covers for the rest of the turn.
    pub turn_key: Option<String>,
    pub input: Option<Value>,
}

impl Decision {
    pub const ALLOW: Self = Self::Allow { input: None };

    fn ask(title: &str, target: String) -> Card {
        Card {
            title: title.to_string(),
            target,
            ..Card::default()
        }
    }
}

/// A chat, as the rules need to know it. Paths of folders are without links.
pub struct Scope<'a> {
    pub access: Access,
    pub project: &'a str,
    pub home: &'a str,
    /// Folders the user gave to this chat on a card.
    pub roots: &'a [String],
    /// Brand kits, graphic libraries and skills: read, never written.
    pub sanctioned: &'a [String],
    /// Folders the user named and hasn't given yet.
    pub candidates: &'a [String],
    pub grants: &'a HashSet<String>,
    /// The turn has read the web.
    pub is_web_used: bool,
    /// Texts like secrets that this turn read from files.
    pub tainted: &'a [String],
    pub claude_folders: &'a [String],
    pub data_folder: Option<&'a str>,
    pub disk: &'a dyn Disk,
    /// Whether the file at this path without links is media of the film, and really a picture, a
    /// video or a sound.
    pub is_film_media: &'a dyn Fn(&str) -> bool,
}

/// A command that runs exactly as it was asked, in a folder of its own.
pub struct Run<'a> {
    pub command: &'a str,
    /// None: the agent didn't say.
    pub folder: Option<&'a str>,
    /// What it asks for beside running, for people.
    pub wants: Option<&'a str>,
}

/// What may happen to a command of an agent that can't be given a changed one.
pub fn decide_run(run: &Run, scope: &Scope) -> Decision {
    Judge::new(scope).run(run)
}

/// What may happen to a call of a tool that isn't Uncut's.
pub fn decide(tool: &str, input: &Value, scope: &Scope) -> Decision {
    let nothing = Value::Object(Map::new());
    let input = if input.is_object() || input.is_array() {
        input
    } else {
        &nothing
    };
    if tool.starts_with("mcp__uncut__") || SAFE_TOOLS.contains(&tool) {
        return Decision::ALLOW;
    }
    let judge = Judge::new(scope);
    match tool {
        "WebSearch" => judge.search(text_at(input, "query")),
        "WebFetch" => judge.fetch(text_at(input, "url")),
        "Bash" | "PowerShell" => judge.command(tool, input),
        _ if READ_TOOLS.contains(&tool) => judge.read(tool, input),
        _ if WRITE_TOOLS.contains(&tool) => judge.write(tool, input),
        _ => judge.unknown(tool, input),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Zone {
    Cache,
    Project,
    Root,
    Sanctioned,
    Outside,
}

struct Judge<'a> {
    scope: &'a Scope<'a>,
    cache: String,
    /// Only outside Auto, where Claude Code's own judgement covers what follows the web.
    is_web_used: bool,
    data: Option<String>,
    /// Claude Code's folder where the user moved it, without links.
    moved_claude: Vec<String>,
    claude: Vec<String>,
}

impl<'a> Judge<'a> {
    fn new(scope: &'a Scope<'a>) -> Self {
        let real = |path: &str| real(path, scope.home, scope.home, scope.disk);
        let mut moved_claude: Vec<String> = Vec::new();
        for folder in scope.claude_folders.iter().map(|folder| real(folder)) {
            if !moved_claude.contains(&folder) {
                moved_claude.push(folder);
            }
        }
        let own = real(&posix::join(scope.home, ".claude"));
        let claude = [own].into_iter().chain(moved_claude.clone()).collect();
        Self {
            cache: posix::join(scope.project, ".cache"),
            is_web_used: scope.is_web_used && scope.access != Access::Auto,
            data: scope.data_folder.map(real),
            moved_claude,
            claude,
            scope,
        }
    }

    fn real(&self, path: &str, base: &str) -> String {
        real(path, base, self.scope.home, self.scope.disk)
    }

    fn shown(&self, path: &str) -> String {
        shown(path, self.scope.project, self.scope.home)
    }

    fn zone(&self, path: &str) -> Zone {
        let is_root = |root: &String| path != root && inside(path, root);
        if inside(path, &self.cache) {
            Zone::Cache
        } else if inside(path, self.scope.project) {
            Zone::Project
        } else if self.scope.roots.iter().any(is_root) {
            Zone::Root
        } else if self.scope.sanctioned.iter().any(|it| inside(path, it)) {
            Zone::Sanctioned
        } else {
            Zone::Outside
        }
    }

    fn is_in_claude(&self, path: &str) -> bool {
        self.claude.iter().any(|folder| inside(path, folder))
    }

    /// Output of this project's tools that Claude Code saved for the agent to read.
    fn is_tool_output(&self, path: &str) -> bool {
        let is_kept = |sign: char| sign.is_ascii_alphanumeric();
        let project = self.scope.project.encode_utf16();
        let name: String = project
            .map(|unit| char::from_u32(unit.into()).filter(|it| is_kept(*it)))
            .map(|sign| sign.unwrap_or('-'))
            .collect();
        self.claude.iter().any(|claude| {
            let results = posix::join(claude, &format!("projects/{name}"));
            let is_there = inside(path, &results);
            let rest = posix::below(path, &results).unwrap_or_default();
            is_there && rest.split('/').nth(1) == Some("tool-results")
        })
    }

    fn reference(&self, path: &str) -> Option<Reference> {
        if self.is_web_used {
            return None;
        }
        let data = self.data.as_deref();
        reference(path, self.scope.project, self.scope.home, data)
    }

    fn is_in_data(&self, path: &str) -> bool {
        self.data.as_ref().is_some_and(|data| inside(path, data))
    }

    /// A folder the user gave, or in Auto just named.
    fn is_given(&self, path: &str) -> bool {
        let named: &[String] = match self.scope.access {
            Access::Auto => self.scope.candidates,
            Access::Look | Access::Ask => &[],
        };
        let mut folders = self.scope.roots.iter().chain(named);
        !self.is_web_used && !self.is_in_data(path) && folders.any(|it| inside(path, it))
    }

    fn claude_refusal(&self) -> String {
        let folder = match self.moved_claude.is_empty() {
            true => "~/.claude",
            false => "Claude Code's folder (~/.claude, and CLAUDE_CONFIG_DIR)",
        };
        format!(
            "Not done: {folder} holds Claude Code's settings and other conversations. Only this project's saved tool output (its tool-results folders) is read there."
        )
    }

    fn is_granted(&self, grant: &str) -> bool {
        self.scope.grants.contains(grant)
    }

    /// The card for a path outside. A folder the user named is offered instead of the path.
    fn outside(&self, title: &str, path: &str, remembered: Option<String>) -> Decision {
        let scope = self.scope;
        let named = scope.candidates.iter().find(|folder| {
            path != *folder && inside(path, folder) && !scope.roots.contains(folder)
        });
        if let Some(folder) = named {
            return Decision::Ask(Card {
                why: Some(format!(
                    "{title}: {}. Always lets this chat read files in that folder (writing there still asks).",
                    self.shown(path)
                )),
                grant: Some(format!("Root:{folder}")),
                turn_key: remembered,
                ..Decision::ask("Use a folder you mentioned", self.shown(folder))
            });
        }
        let why = match self.is_web_used {
            true => "It's outside the project, and this turn has read the web.",
            false => "It's outside the project folder.",
        };
        Decision::Ask(Card {
            why: Some(why.to_string()),
            grant: remembered.clone(),
            turn_key: remembered,
            ..Decision::ask(title, self.shown(path))
        })
    }

    fn leak<'t>(&'t self, text: &'t str) -> Option<&'t str> {
        let tainted = self.scope.tainted.iter().map(String::as_str);
        tainted.into_iter().find(|secret| text.contains(secret))
    }

    fn search(&self, query: &str) -> Decision {
        let why = if self.leak(query).or_else(|| secretish(query)).is_some() {
            "The search carries a secret-looking string."
        } else if utf16_len(query) > LONGEST_SEARCH {
            "The search is very long."
        } else {
            return Decision::ALLOW;
        };
        Decision::Ask(Card {
            why: Some(why.to_string()),
            ..Decision::ask("Search the web", head(query, SHOWN_TARGET))
        })
    }

    fn fetch(&self, address: &str) -> Decision {
        let why = match self.leak(address) {
            Some(_) => Some("The address carries text read from a file in this turn."),
            None => address_problem(address),
        };
        let Some(why) = why else {
            return Decision::ALLOW;
        };
        Decision::Ask(Card {
            why: Some(why.to_string()),
            ..Decision::ask("Open a web address", head(address, SHOWN_TARGET))
        })
    }

    fn read(&self, tool: &str, input: &Value) -> Decision {
        let path = tool_path(input);
        if path.is_empty() {
            return self.read_from(tool, input, self.scope.project);
        }
        self.strictest(path, |base| self.read_from(tool, input, base))
    }

    fn read_from(&self, tool: &str, input: &Value, base: &str) -> Decision {
        let path = tool_path(input);
        let folders = fixed_folders(tool, input);
        let mut targets = vec![base.to_string()];
        for folder in folders {
            let is_own = folder == path || folder == ".";
            let from = if is_own { self.scope.project } else { base };
            targets.push(self.real(&folder, from));
        }
        let mut cards = targets.iter().map(|path| self.read_one(tool, path));
        cards
            .find(|decision| *decision != Decision::ALLOW)
            .unwrap_or(Decision::ALLOW)
    }

    fn read_one(&self, tool: &str, path: &str) -> Decision {
        let zone = self.zone(path);
        let is_sanctioned = zone == Zone::Sanctioned && !self.is_web_used;
        if self.is_in_claude(path) {
            return match self.is_tool_output(path) || is_sanctioned {
                true => Decision::ALLOW,
                false => Decision::Deny(self.claude_refusal()),
            };
        }
        let is_near = match zone {
            Zone::Cache | Zone::Project => true,
            Zone::Root => !self.is_web_used,
            Zone::Sanctioned => is_sanctioned,
            Zone::Outside => false,
        };
        let is_reference = match self.reference(path) {
            Some(Reference::Read) => true,
            Some(Reference::List) => tool == "Glob" || tool == "LS",
            None => false,
        };
        if is_near || self.is_given(path) || is_reference {
            return Decision::ALLOW;
        }
        let models = self.data.as_ref().map(|data| posix::join(data, "models"));
        if models.is_some_and(|models| inside(path, &models)) {
            return Decision::Deny(SPEECH_REFUSAL.to_string());
        }
        let grant = format!("Read:{path}");
        if self.is_granted(&grant) {
            return Decision::ALLOW;
        }
        let is_auto = self.scope.access == Access::Auto;
        if is_auto && tool == "Read" && (self.scope.is_film_media)(path) {
            return Decision::ALLOW;
        }
        let title = match tool {
            "Read" => "Read a file",
            _ => "Look in a folder",
        };
        self.outside(title, path, Some(grant))
    }

    fn write(&self, tool: &str, input: &Value) -> Decision {
        if self.scope.access == Access::Look {
            return Decision::Deny(format!(
                "Not done: this chat is set to \"{}\", so files can't be written or edited. Say what you would change; the user can switch the access in the composer.",
                self.scope.access.name()
            ));
        }
        let path = tool_path(input);
        if path.is_empty() {
            return Decision::Deny("Not done: no file path.".to_string());
        }
        self.strictest(path, |path| self.write_one(tool, path))
    }

    /// Tools differ in what they do with blanks around a path and with `..` after a link, so both
    /// files count.
    fn strictest(&self, path: &str, decide: impl Fn(&str) -> Decision) -> Decision {
        let project = self.scope.project;
        let decision = decide(&self.real(path, project));
        let is_plain = trim(path) == path && !path.contains("..");
        if decision != Decision::ALLOW || is_plain {
            return decision;
        }
        decide(&real_as_written(path, project, self.scope.disk))
    }

    fn write_one(&self, tool: &str, path: &str) -> Decision {
        let shown = self.shown(path);
        if let Some(refusal) = self.never_written(path, &shown) {
            return Decision::Deny(refusal);
        }
        let title = match tool {
            "Write" => "Write a file",
            _ => "Edit a file",
        };
        let card = Decision::ask(title, shown.clone());
        if has_claude_folder(path) {
            let why = "It's in a .claude folder, where Claude Code reads skills, hooks and settings from.";
            return Decision::Ask(Card {
                why: Some(why.to_string()),
                ..card
            });
        }
        match self.zone(path) {
            Zone::Cache => return Decision::ALLOW,
            Zone::Sanctioned => {
                return Decision::Deny(format!(
                    "Not done: {shown} is in the brand kit's folder, Uncut's graphic libraries or one of the user's Claude Code skills, which are only read. Change a kit with brand_write; write your own files in the project."
                ));
            }
            Zone::Project => {
                let grant = format!("Write:{path}");
                let is_auto = self.scope.access == Access::Auto;
                let is_free = is_auto && !is_hidden(path, self.scope.project);
                if is_free || self.is_granted(&grant) {
                    return Decision::ALLOW;
                }
                return Decision::Ask(Card {
                    why: is_auto.then(|| HIDDEN.to_string()),
                    grant: Some(grant),
                    ..card
                });
            }
            Zone::Root | Zone::Outside => {}
        }
        match self.scope.roots.iter().find(|root| inside(path, root)) {
            Some(root) => write_in_root(path, root, card),
            None => self.outside(title, path, None),
        }
    }

    fn never_written(&self, path: &str, shown: &str) -> Option<String> {
        if is_owned(path, self.scope.project) {
            return Some(format!(
                "Not done: {shown} is Uncut's own file; writing it by hand would fight the open project. Change the project with timeline_edit and the other Uncut tools."
            ));
        }
        self.is_in_claude(path).then(|| {
            format!(
                "Not done: {shown} is in Claude Code's own folder (settings and other conversations), which is never written."
            )
        })
    }

    fn unknown(&self, tool: &str, input: &Value) -> Decision {
        if self.scope.access == Access::Look {
            return Decision::Deny(format!(
                "Not done: this chat is set to \"{}\" ({tool} refused). Say what you would do instead.",
                self.scope.access.name()
            ));
        }
        let grant = format!("Tool:{tool}");
        if self.is_granted(&grant) {
            return Decision::ALLOW;
        }
        let target = head(&stringify(input), SHOWN_TARGET);
        Decision::Ask(Card {
            grant: Some(grant),
            ..Decision::ask(&format!("Use {tool}"), target)
        })
    }
}

/// A folder the user gave is for reading. A write there asks each time.
fn write_in_root(path: &str, root: &str, card: Card) -> Decision {
    let rest = posix::below(path, root).unwrap_or_default();
    let is_shut = |part: &str| part.starts_with('.') || part.to_lowercase().ends_with(".uncut");
    if rest.split('/').any(is_shut) {
        return Decision::Deny(format!(
            "Not done: {} is inside a hidden folder or another Uncut project; files there aren't written.",
            card.target
        ));
    }
    Decision::Ask(Card {
        why: Some("It's in a folder you mentioned, outside the project.".to_string()),
        ..card
    })
}

/// The file a tool reads or writes, if it names one.
pub fn tool_path(input: &Value) -> &str {
    let named = ["file_path", "notebook_path", "path"].map(|key| text_at(input, key));
    named
        .into_iter()
        .find(|path| !path.is_empty())
        .unwrap_or_default()
}

/// The folders that patterns point at by themselves: what comes before their first wildcard.
fn fixed_folders(tool: &str, input: &Value) -> Vec<String> {
    let pattern = text_at(input, "pattern");
    let globs = match tool {
        "Grep" => Some(text_at(input, "glob")).filter(|glob| *glob != pattern),
        _ => Some(pattern),
    };
    let globs = globs.into_iter().filter(|glob| !glob.is_empty());
    let folder_of = |glob: &str| {
        let is_wild = |part: &&str| part.contains(['*', '?', '[', '{']);
        let parts: Vec<&str> = glob.split('/').collect();
        let fixed = parts.iter().take_while(|part| !is_wild(part)).copied();
        let folder = fixed.collect::<Vec<_>>().join("/");
        match folder.is_empty() {
            true if glob.starts_with('/') => Some("/".to_string()),
            true => None,
            false => Some(folder),
        }
    };
    globs.filter_map(folder_of).collect()
}
