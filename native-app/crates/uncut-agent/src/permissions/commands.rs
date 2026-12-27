//! Commands of the shell: plain reads run in Auto, what names Uncut's or Claude Code's own data is
//! refused, everything else asks.

use std::cell::Cell;

use serde_json::{Value, json};
use uncut_compat::text::{is_white_space, trim};

use super::access::Access;
use super::paths::{Reference, has_claude_folder, inside, is_hidden, real_as_written};
use super::shell::{Zones, destructive, not_reads, pinned_to_project, segments, simple, words};
use super::{Card, Decision, HIDDEN, Judge, Run, SPEECH_REFUSAL};
use crate::js::{cut, head, patterns, patterns_in_any_case, text_at};
use crate::posix;

patterns! {
    CLAUDE_NAMED = r#"(?:^|[\s"'=\/~])\.claude(?:\/|[\s"';|&)]|$)"#;
    COPY_OR_FOLDER = r"\b(?:mkdir|cp)\b";
    ASSIGNMENT = r"^[A-Za-z_][A-Za-z0-9_]*=";
    ENV_LEAVES = r"^(?:-[a-zA-Z0]*[CS]|--(?:chd|sp))";
    GIT_LEAVES = r"^(?:-C|--(?:git-dir|work-tree))";
    MAKE_LEAVES = r"^(?:-[a-zA-Z]*C|--dir)";
    TAR_LEAVES = r"^(?:-[a-zA-Z]*C|--dir|[a-zA-Z]*C[a-zA-Z]*$)";
    PNPM_LEAVES = r"^(?:-C|--(?:dir|cwd|chdir))";
}
patterns_in_any_case! {
    APP_DATA = r"Application\\?\s+Support";
    ANY_CLAUDE = r#"(?:^|[\s"'=\/~])\.claude(?:\/|[\s"';|&)]|$)"#;
    HOME_CLAUDE = r"(?:~|\$HOME|\$\{HOME\})\/\.claude";
    OWN_FILE = r"project\.json|history\.db|brand\/active\.json|agent\/turns";
    SPEECH_HUNT = r"whisper|ggml|\.bin\b|\/models\b";
}

const RUN: &str = "Run a command";
const SHOWN_COMMAND: usize = 4000;
const SHOWN_PIECE: usize = 200;
const SHOWN_PIECES: usize = 4;

const PLAIN_READS: &str = "ls, cat, head, tail, stat, wc or grep (paths written out: no ~, .., globs or $) of files in this project, another Uncut project (its project.json, brief.json, storyboard.json, graphics/, brand/ and reviews/; ls of its folder and media/), a folder you were given, Uncut's brand kits or its graphic libraries, piped into head, tail, grep, wc, sort, uniq or a jq path at most";
const PLAIN_JOINS: &str = "joined by ; or && (cd allowed), no redirects but 2>/dev/null and 2>&1";

/// Their options read or write any file.
const FILE_TOOLS: [&str; 20] = [
    "ffmpeg", "ffprobe", "ffplay", "file", "wc", "tar", "zip", "unzip", "cp", "mv", "ln", "rsync",
    "curl", "wget", "tee", "dd", "install", "sips", "convert", "magick",
];
/// They run other programs.
const WRAPPERS: [&str; 50] = [
    "env",
    "time",
    "command",
    "exec",
    "nice",
    "nohup",
    "timeout",
    "builtin",
    "xargs",
    "sh",
    "bash",
    "zsh",
    "dash",
    "fish",
    "ksh",
    "csh",
    "tcsh",
    "source",
    ".",
    "eval",
    "python",
    "python3",
    "node",
    "perl",
    "ruby",
    "php",
    "osascript",
    "open",
    "deno",
    "bun",
    "npx",
    "pnpm",
    "npm",
    "yarn",
    "make",
    "awk",
    "sed",
    "find",
    "git",
    "sudo",
    "su",
    "doas",
    "watch",
    "parallel",
    "script",
    "expect",
    "tclsh",
    "lua",
    "swift",
    "java",
];

fn plain() -> String {
    format!(
        "{PLAIN_READS}, or cp of such files (not a kit's or this project's project.json) into the project; {PLAIN_JOINS}"
    )
}

/// Whether the command names a folder with data of apps, or Uncut's own.
fn names_app_data(command: &str, data: Option<&str>) -> bool {
    let data = data.filter(|data| !data.is_empty());
    let is_ours = data.is_some_and(|data| command.contains(data.trim_end_matches('/')));
    is_ours || APP_DATA.is_match(command)
}

fn without_home_claude(command: &str, home: &str) -> String {
    let claude = format!("{}/.claude", home.trim_end_matches('/'));
    let command = command.replace(&claude, "");
    HOME_CLAUDE.replace_all(&command, "").into_owned()
}

/// Whether a program among the words is told to work in another folder.
fn leaves_folder(command: &[String]) -> bool {
    let words: Vec<&str> = command
        .iter()
        .flat_map(|word| word.split(is_white_space))
        .collect();
    words.iter().enumerate().any(|(at, word)| {
        let option = match word.rsplit('/').next() {
            Some("env") => &ENV_LEAVES,
            Some("git") => &GIT_LEAVES,
            Some("make") => &MAKE_LEAVES,
            Some("tar") => &TAR_LEAVES,
            Some("pnpm") => &PNPM_LEAVES,
            _ => return false,
        };
        words[at + 1..].iter().any(|later| option.is_match(later))
    })
}

/// The part of a refusal that names what kept a line from being a plain read.
fn offending(pieces: &[String]) -> String {
    if pieces.first().is_some_and(|piece| piece == "the line") {
        return "the line uses other shell syntax".to_string();
    }
    let shown: Vec<String> = pieces
        .iter()
        .take(SHOWN_PIECES)
        .map(|piece| format!("`{}`", head(piece, SHOWN_PIECE)))
        .collect();
    let more = match pieces.len().saturating_sub(SHOWN_PIECES) {
        0 => String::new(),
        more => format!(" (and {more} more)"),
    };
    match shown.split_last() {
        None => String::new(),
        Some((only, [])) => format!("{only} isn't one"),
        Some((last, others)) => format!("{} and {last}{more} aren't", others.join(", ")),
    }
}

/// The paths among the words that name Claude Code's folder, each up to where the shell or a tool
/// would read something else into it.
fn claude_paths(command: &str, is_named: impl Fn(&str) -> bool) -> Vec<String> {
    let words = segments(command).into_iter().flat_map(|it| words(&it));
    words
        .filter(|word| is_named(word))
        .map(|word| {
            let path = ASSIGNMENT.replace(&word, "");
            let fixed = path.split(['$', '*', '?', '[', '{']).next();
            fixed.unwrap_or_default().trim_end_matches('/').to_string()
        })
        .filter(|path| !path.is_empty())
        .collect()
}

fn with_command(input: &Value, command: String) -> Value {
    let mut input = input.clone();
    if input.is_object() {
        input["command"] = json!(command);
    }
    input
}

/// Where a line runs.
struct Place<'a> {
    folder: &'a str,
    /// The line runs as `pinned_to_project` writes it.
    is_pinned: bool,
}

impl Judge<'_> {
    pub(super) fn command(&self, tool: &str, input: &Value) -> Decision {
        let place = Place {
            folder: self.scope.project,
            is_pinned: true,
        };
        self.command_in(&place, tool, input)
    }

    pub(super) fn run(&self, run: &Run) -> Decision {
        let folder = run.folder.filter(|folder| folder.starts_with('/'));
        let real = folder.map(|folder| real_as_written(folder, "/", self.scope.disk));
        let place = Place {
            folder: real.as_deref().unwrap_or(self.scope.project),
            is_pinned: false,
        };
        let input = json!({ "command": run.command });
        let decision = self.command_in(&place, "Bash", &input);
        let why = match (&real, run.wants) {
            (_, Some(wants)) => wants.to_string(),
            (None, _) => "The agent didn't say in which folder it runs.".to_string(),
            (Some(folder), _) if !inside(folder, self.scope.project) => {
                format!(
                    "It runs in {}, outside the project folder.",
                    self.shown(folder)
                )
            }
            _ => return decision,
        };
        match decision {
            Decision::Deny(_) => decision,
            Decision::Allow { .. } => Decision::Ask(Card {
                why: Some(why),
                ..Decision::ask(RUN, cut(run.command, SHOWN_COMMAND))
            }),
            Decision::Ask(card) => Decision::Ask(Card {
                why: Some(
                    [Some(why), card.why]
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>()
                        .join(" "),
                ),
                grant: None,
                ..card
            }),
        }
    }

    fn command_in(&self, place: &Place, tool: &str, input: &Value) -> Decision {
        let command = text_at(input, "command");
        if self.scope.access == Access::Look {
            return Decision::Deny(format!(
                "Not done: this chat is set to \"{}\", so commands don't run. Read with Read and the web tools instead, or say what you would run; the user can switch the access in the composer.",
                self.scope.access.name()
            ));
        }
        let writes_hidden = Cell::new(false);
        let pieces = match tool {
            "Bash" => self.not_reads(command, place, &writes_hidden),
            _ => vec!["the line".to_string()],
        };
        if pieces.is_empty() {
            return self.plain_read(command, place, input, writes_hidden.get());
        }
        let offending = offending(&pieces);
        self.names_claude(command, input, &offending)
            .or_else(|| self.names_data(command, &offending))
            .or_else(|| self.names_own_file(command, &offending))
            .unwrap_or_else(|| self.any_other(command, place))
    }

    fn not_reads(&self, command: &str, place: &Place, writes_hidden: &Cell<bool>) -> Vec<String> {
        let is_readable = |path: &str| {
            let is_reference = || self.reference(path) == Some(Reference::Read);
            let is_ours = !self.is_in_claude(path) && (self.is_given(path) || is_reference());
            self.is_tool_output(path) || is_ours
        };
        let is_listable =
            |path: &str| !self.is_in_claude(path) && self.reference(path) == Some(Reference::List);
        let names_claude = self.names_a_claude_folder(command);
        let zones = Zones {
            project: self.scope.project,
            start: place.folder,
            is_pinned: place.is_pinned,
            sanctioned: match self.is_web_used {
                true => &[],
                false => self.scope.sanctioned,
            },
            is_readable: &is_readable,
            is_listable: &is_listable,
            is_writable: &|path| {
                let rest = posix::below(path, self.scope.project);
                names_claude || !has_claude_folder(rest.unwrap_or(path))
            },
            writes: &|path| {
                writes_hidden.set(writes_hidden.get() || is_hidden(path, self.scope.project));
            },
            names: &|folder| self.scope.disk.names(folder),
        };
        let real = |path: &str, base: &str| real_as_written(path, base, self.scope.disk);
        not_reads(command, &real, &zones)
    }

    /// Writes there are asked about with a reason of their own.
    fn names_a_claude_folder(&self, command: &str) -> bool {
        ANY_CLAUDE.is_match(&without_home_claude(command, self.scope.home))
    }

    fn plain_read(
        &self,
        command: &str,
        place: &Place,
        input: &Value,
        writes_hidden: bool,
    ) -> Decision {
        let pinned = with_command(input, pinned_to_project(command, self.scope.project));
        let card = Card {
            input: Some(pinned.clone()),
            ..Decision::ask(RUN, cut(command, SHOWN_COMMAND))
        };
        if self.names_a_claude_folder(command) && COPY_OR_FOLDER.is_match(command) {
            let why = "It writes into a .claude folder, where Claude Code reads skills, hooks and settings from.";
            return Decision::Ask(Card {
                why: Some(why.to_string()),
                ..card
            });
        }
        let grant = self.grant_of(command, place);
        let is_auto = self.scope.access == Access::Auto;
        if (is_auto && !writes_hidden) || self.is_granted(&grant) {
            return Decision::Allow {
                input: Some(pinned),
            };
        }
        Decision::Ask(Card {
            why: is_auto.then(|| HIDDEN.to_string()),
            grant: Some(grant),
            ..card
        })
    }

    /// Whether the text has the path of Claude Code's folder where the user moved it.
    fn names_moved_claude(&self, text: &str) -> bool {
        let folders = self.scope.claude_folders.iter().chain(&self.moved_claude);
        folders
            .into_iter()
            .any(|folder| text.contains(folder.trim_end_matches('/')))
    }

    fn names_claude(&self, command: &str, input: &Value, offending: &str) -> Option<Decision> {
        let is_named = |text: &str| CLAUDE_NAMED.is_match(text) || self.names_moved_claude(text);
        if !is_named(command) {
            return None;
        }
        let named = claude_paths(command, is_named);
        let all = |is: &dyn Fn(&str) -> bool| {
            let real = |path: &String| self.real(path, self.scope.project);
            !named.is_empty() && named.iter().all(|path| is(&real(path)))
        };
        if all(&|path| self.is_tool_output(path)) {
            return Some(Decision::Deny(format!(
                "Not done: this project's saved tool output (its tool-results folder) is used only by plain reads ({PLAIN_READS}; {PLAIN_JOINS}); {offending}. Read images and text with Read; Claude Code blocks every cp out of that folder."
            )));
        }
        let is_projects = all(&|path| inside(path, self.scope.project));
        if is_projects && self.reaches_only_project(command) {
            let why = "It names this project's .claude folder, where Claude Code reads skills, hooks and settings from.";
            let pinned = pinned_to_project(command, self.scope.project);
            return Some(Decision::Ask(Card {
                why: Some(why.to_string()),
                input: Some(with_command(input, pinned)),
                ..Decision::ask(RUN, cut(command, SHOWN_COMMAND))
            }));
        }
        Some(Decision::Deny(format!(
            "{} Commands there run only as plain reads ({}); {offending}.",
            self.claude_refusal(),
            plain()
        )))
    }

    /// One plain command: a `cd`, a `$` or a second command could put a relative `.claude` in the
    /// home folder.
    fn reaches_only_project(&self, command: &str) -> bool {
        let is_staying = simple(command).is_ok_and(|words| !leaves_folder(&words));
        let is_own = self.scope.access == Access::Auto && OWN_FILE.is_match(command);
        is_staying
            && !is_own
            && without_home_claude(command, self.scope.home) == command
            && !self.names_moved_claude(command)
            && !names_app_data(command, self.scope.data_folder)
    }

    fn names_data(&self, command: &str, offending: &str) -> Option<Decision> {
        if !names_app_data(command, self.scope.data_folder) {
            return None;
        }
        if SPEECH_HUNT.is_match(command) {
            return Some(Decision::Deny(SPEECH_REFUSAL.to_string()));
        }
        Some(Decision::Deny(format!(
            "Not done: commands don't touch apps' data (~/Library/Application Support) except plain reads of Uncut's brand kits and graphic libraries ({}); {offending}. Run the reads on their own, or use Read for those files, and Uncut's tools for the rest.",
            plain()
        )))
    }

    fn names_own_file(&self, command: &str, offending: &str) -> Option<Decision> {
        if self.scope.access != Access::Auto || !OWN_FILE.is_match(command) {
            return None;
        }
        Some(Decision::Deny(format!(
            "Not done: a command naming Uncut's own files (project.json, history.db, agent/, brand/active.json) runs only as a plain read ({}); {offending}. Run the read on its own or use Read. This project's data comes from project_read, and Claude Code blocks any cp of its project.json; to run another program on another project's, copy that one first (mkdir -p .cache/work && cp <that project>/project.json .cache/work/ref.json) and use the copy. Change the project with timeline_edit and the other Uncut tools.",
            plain()
        )))
    }

    fn any_other(&self, command: &str, place: &Place) -> Decision {
        let card = Decision::ask(RUN, cut(command, SHOWN_COMMAND));
        let hint = destructive(command, self.scope.project, self.scope.home);
        let hint = hint.map(|hint| format!("It {hint}."));
        let words = simple(command);
        let name = match &words {
            Ok(words) => words.first().map_or("", String::as_str),
            Err(_) => "",
        };
        let why = match &words {
            Err(problem) => Some(format!("It can't be checked: {problem}.")),
            Ok(_) if FILE_TOOLS.contains(&name) => Some(format!(
                "{name} can read and write files anywhere through its options; media work goes through Uncut's tools."
            )),
            Ok(_) if name.contains('/') => {
                Some("It runs a program by its path, which can do anything.".to_string())
            }
            Ok(_) if WRAPPERS.contains(&name) => {
                Some(format!("It runs {name}, which can do anything."))
            }
            Ok(_) => None,
        };
        if hint.is_some() || why.is_some() {
            return Decision::Ask(Card {
                why: hint.or(why),
                ..card
            });
        }
        let grant = self.grant_of(command, place);
        if self.is_granted(&grant) {
            return Decision::ALLOW;
        }
        Decision::Ask(Card {
            grant: Some(grant),
            ..card
        })
    }

    /// A yes for the project's folder is none for another one.
    fn grant_of(&self, command: &str, place: &Place) -> String {
        match place.folder == self.scope.project {
            true => format!("Bash:{}", trim(command)),
            false => format!("Bash in {}:{}", place.folder, trim(command)),
        }
    }
}
