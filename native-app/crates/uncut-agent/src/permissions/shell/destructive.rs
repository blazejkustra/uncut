use uncut_compat::text::is_white_space;

use super::words::{segments, words};
use crate::js::{patterns, patterns_in_any_case};
use crate::permissions::paths::{absolute, inside};
use crate::posix::basename;

patterns! {
    ASSIGNMENT = r"^[A-Za-z_][A-Za-z0-9_]*=";
    CURL_SENDS = r"^--(?:data|form|upload-file|json)|^-[a-zA-Z]*[dFT]";
    CURL = r"\bcurl\b";
    WGET_SENDS = r"^--(?:post|put|body|method)";
    OTHER_HOST = r"^[^\/\s]+:";
    LAST_STARS = r"\/?\*+$";
    REDIRECT = r#"(?:^|[^<>&\d])(?:\d+|&)?>>?\s*("[^"]+"|'[^']+'|[^\s;&|]+)"#;
    OUTER_QUOTES = r#"^["']|["']$"#;
}
patterns_in_any_case! {
    CHANGING_METHOD = r"^(?:POST|PUT|PATCH|DELETE)$";
}

const PASSED_OVER: [&str; 5] = ["command", "exec", "time", "nohup", "env"];
const OTHER_USERS: [&str; 3] = ["sudo", "su", "doas"];
const SHELLS: [&str; 4] = ["bash", "sh", "zsh", "dash"];
const UNSEEN: [&str; 7] = ["rm", "rmdir", "shred", "sudo", "mv", "chmod", "chown"];
const REMOVERS: [&str; 4] = ["rm", "rmdir", "shred", "srm"];
const TALKERS: [&str; 8] = [
    "scp", "sftp", "ftp", "nc", "ncat", "netcat", "telnet", "ssh",
];
const SYSTEM: [&str; 14] = [
    "mkfs",
    "diskutil",
    "dd",
    "fdisk",
    "shutdown",
    "reboot",
    "halt",
    "launchctl",
    "csrutil",
    "spctl",
    "systemsetup",
    "defaults",
    "crontab",
    "chown",
];
const WRITERS: [&str; 5] = ["mv", "cp", "ln", "tee", "install"];

/// Lines in lines that are looked into, so that a line made to nest can't use up the stack.
const DEEPEST: usize = 64;

/// Why a line destroys something, sends something or writes outside the project. It asks each time.
pub fn destructive(line: &str, project: &str, home: &str) -> Option<String> {
    Judge {
        project,
        home,
        depth: 0,
    }
    .line(line)
}

#[derive(Clone, Copy)]
struct Judge<'a> {
    project: &'a str,
    home: &'a str,
    depth: usize,
}

/// The program of a command and its words, past `NAME=value` and what only starts it.
struct Command<'a> {
    name: &'a str,
    args: &'a [String],
    words: &'a [String],
}

impl<'a> Command<'a> {
    fn of(words: &'a [String]) -> Self {
        let is_before =
            |word: &String| ASSIGNMENT.is_match(word) || PASSED_OVER.contains(&word.as_str());
        let at = words.iter().position(|word| !is_before(word));
        let at = at.unwrap_or(words.len());
        Self {
            name: words.get(at).map_or("", |word| basename(word)),
            args: words.get(at + 1..).unwrap_or_default(),
            words,
        }
    }

    fn has(&self, word: &str) -> bool {
        self.args.iter().any(|it| it == word)
    }

    fn is_one_of(&self, names: &[&str]) -> bool {
        names.contains(&self.name)
    }

    /// The words that are no options.
    fn paths(&self) -> impl Iterator<Item = &'a str> {
        let words = self.args.iter().map(String::as_str);
        words.filter(|word| !word.starts_with('-'))
    }
}

impl Judge<'_> {
    fn line(self, line: &str) -> Option<String> {
        if self.depth > DEEPEST {
            return Some("runs lines inside lines, too deep to check".to_string());
        }
        let mut folder = self.project.to_string();
        for segment in segments(line) {
            let words = words(&segment);
            let command = Command::of(&words);
            if command.is_one_of(&["cd", "pushd"]) {
                folder = self.entered(&command, &folder);
                continue;
            }
            let is_ours = |path: &str| self.is_ours(path, &folder);
            let hint = self
                .runs_another(&command)
                .or_else(|| removes(&command, is_ours))
                .or_else(|| sends(&command))
                .or_else(|| self.quoted_curl(&command))
                .or_else(|| talks(&command))
                .or_else(|| changes_system(&command, is_ours))
                .or_else(|| writes(&command, is_ours))
                .or_else(|| finds_to_delete(&command, is_ours))
                .or_else(|| redirects(&segment, is_ours));
            if hint.is_some() {
                return hint;
            }
        }
        None
    }

    fn deeper(self, line: &str) -> Option<String> {
        Self {
            depth: self.depth + 1,
            ..self
        }
        .line(line)
    }

    fn entered(&self, command: &Command, folder: &str) -> String {
        let to = command.paths().next().unwrap_or("~");
        match to.contains(['$', '`']) {
            true => "/".to_string(),
            false => absolute(to, folder, self.home),
        }
    }

    /// Whether the path is in the project, without being the project. What a variable holds is
    /// unknown.
    fn is_ours(&self, path: &str, folder: &str) -> bool {
        if path.is_empty() || path.contains(['$', '`']) {
            return false;
        }
        let path = LAST_STARS.replace(path, "");
        let path = if path.is_empty() { "." } else { &path };
        let path = absolute(path, folder, self.home);
        path != self.project && inside(&path, self.project)
    }

    fn runs_another(self, command: &Command) -> Option<String> {
        let name = command.name;
        if command.is_one_of(&OTHER_USERS) {
            return Some(format!("{name} runs as another user"));
        }
        if command.is_one_of(&SHELLS)
            && let Some(at) = command.args.iter().position(|arg| arg == "-c")
        {
            let line = command.args.get(at + 1).map_or("", String::as_str);
            if let Some(hint) = self.deeper(line) {
                return Some(hint);
            }
        }
        if name == "eval" {
            return self.deeper(&command.args.join(" "));
        }
        let is_unseen = |arg: &String| UNSEEN.contains(&basename(arg));
        (name == "xargs" && command.args.iter().any(is_unseen))
            .then(|| "runs a command on files it can't see in advance".to_string())
    }

    /// A line in quotes for whatever runs it, as in `stdbuf bash -c "curl -d ..."`.
    fn quoted_curl(self, command: &Command) -> Option<String> {
        let lines = command
            .words
            .iter()
            .filter(|word| word.contains(is_white_space) && CURL.is_match(word));
        lines.into_iter().find_map(|line| self.deeper(line))
    }
}

fn removes(command: &Command, is_ours: impl Fn(&str) -> bool) -> Option<String> {
    if command.name == "git" && command.has("push") {
        return Some("git push sends commits to a remote".to_string());
    }
    if !command.is_one_of(&REMOVERS) {
        return None;
    }
    let outside: Vec<&str> = command.paths().filter(|path| !is_ours(path)).collect();
    if outside.is_empty() && command.paths().next().is_some() {
        return None;
    }
    let what = match outside.is_empty() {
        true => "files".to_string(),
        false => outside[..outside.len().min(2)].join(", "),
    };
    Some(format!("deletes {what} outside the project"))
}

/// What curl sends, wherever it is among the words: anything before it may be what starts it.
fn sends(command: &Command) -> Option<String> {
    let at = command
        .words
        .iter()
        .position(|word| basename(word) == "curl")?;
    let args = &command.words[at + 1..];
    if args.iter().any(|arg| CURL_SENDS.is_match(arg)) {
        return Some("curl uploads data".to_string());
    }
    let at = args
        .iter()
        .position(|arg| arg == "-X" || arg == "--request")?;
    let method = args.get(at + 1)?;
    let is_changing = CHANGING_METHOD.is_match(method);
    is_changing.then(|| format!("curl sends a {} request", method.to_uppercase()))
}

fn talks(command: &Command) -> Option<String> {
    let name = command.name;
    let any = |is: &dyn Fn(&str) -> bool| command.args.iter().any(|arg| is(arg));
    if name == "wget" && any(&|arg| WGET_SENDS.is_match(arg)) {
        return Some("wget uploads data".to_string());
    }
    if command.is_one_of(&TALKERS) {
        return Some(format!("{name} talks to another machine"));
    }
    let is_remote = |arg: &str| OTHER_HOST.is_match(arg) || arg.starts_with("rsync://");
    (name == "rsync" && any(&is_remote)).then(|| "rsync to another machine".to_string())
}

fn changes_system(command: &Command, is_ours: impl Fn(&str) -> bool) -> Option<String> {
    let name = command.name;
    if command.is_one_of(&SYSTEM) || name.starts_with("mkfs.") {
        return Some(format!("{name} changes the system"));
    }
    let is_far = |path: &str| path.starts_with(['/', '~']) && !is_ours(path);
    (command.is_one_of(&["chmod", "chflags"]) && command.paths().any(is_far))
        .then(|| format!("{name} outside the project"))
}

fn writes(command: &Command, is_ours: impl Fn(&str) -> bool) -> Option<String> {
    if !command.is_one_of(&WRITERS) {
        return None;
    }
    let args = command.args;
    let is_target = |arg: &String| {
        arg == "-t" || arg.starts_with("--target-directory=") || arg == "--target-directory"
    };
    let at = args.iter().position(is_target);
    let target = at.map(|at| match args[at].split('=').nth(1) {
        Some(folder) => folder,
        None => args.get(at + 1).map_or("", String::as_str),
    });
    let has_target = at.is_some_and(|at| args[at].contains('=') || at + 1 < args.len());
    let skipped = at.map_or(0, |at| at + 1);
    let paths: Vec<&str> = args
        .iter()
        .enumerate()
        .filter(|(at, arg)| !arg.starts_with('-') && *at != skipped)
        .map(|(_, arg)| arg.as_str())
        .collect();
    let (last, sources) = match paths.split_last() {
        Some((last, sources)) => (std::slice::from_ref(last), sources),
        None => (&[][..], &[][..]),
    };
    if command.name == "mv" && sources.iter().any(|path| !is_ours(path)) {
        return Some("moves files from outside the project".to_string());
    }
    let written = match target {
        Some(target) if has_target => vec![target],
        _ if command.name == "tee" => paths.clone(),
        _ => last.to_vec(),
    };
    let outside = written.into_iter().find(|path| !is_ours(path))?;
    Some(format!("writes {outside} outside the project"))
}

fn finds_to_delete(command: &Command, is_ours: impl Fn(&str) -> bool) -> Option<String> {
    let is_deleting = command.name == "find" && command.has("-delete");
    let is_outside = command.paths().next().is_some_and(|path| !is_ours(path));
    (is_deleting && is_outside).then(|| "deletes files outside the project".to_string())
}

fn redirects(segment: &str, is_ours: impl Fn(&str) -> bool) -> Option<String> {
    REDIRECT.captures_iter(segment).find_map(|redirect| {
        let target = OUTER_QUOTES.replace_all(&redirect[1], "");
        let is_harmless = target == "/dev/null" || target.starts_with('&') || is_ours(&target);
        (!is_harmless).then(|| format!("writes {target} outside the project"))
    })
}
