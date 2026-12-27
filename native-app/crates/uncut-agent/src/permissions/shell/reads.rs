//! Which commands only read, or make folders and copies in the project.

use uncut_compat::text::{is_white_space, trim};

use super::copy;
use super::filters::is_pure_filter;
use super::plain::is_plain_text;
use super::words::{blanked, segments, simple_with_quotes, unquoted, words};
use crate::js::patterns;
use crate::permissions::paths::{inside, is_owned};

patterns! {
    SYNTAX = r"[$`(){}<>\\\r\x00]|<<|\*\*|\bsudo\b";
    GREP_OPTIONS = r"^-[ivncwxEFohHlLsq]+$";
    COUNT = r"^\d{1,9}$";
    HERE_DOCUMENT = r#"<<(-?)\s*(?:'([A-Za-z_][A-Za-z0-9_]*)'|"([A-Za-z_][A-Za-z0-9_]*)"|([A-Za-z_][A-Za-z0-9_]*))"#;
}

/// Stands for a space with `\` before it while a line is read.
pub(super) const ESCAPED_SPACE: char = '\u{1}';

const WHOLE_LINE: &str = "the line";
const MOST_COMMANDS: usize = 12;
const MOST_STAGES: usize = 6;

/// They write no file.
const HARMLESS_REDIRECTS: [&str; 2] = ["2>/dev/null", "2>&1"];

const LS_OPTIONS: [&str; 10] = [
    "-l", "-a", "-la", "-al", "-lh", "-hl", "-lah", "-alh", "-1", "-h",
];
const WC_OPTIONS: [&str; 11] = [
    "-l", "-w", "-c", "-m", "-lc", "-cl", "-wc", "-cw", "-lw", "-wl", "-lwc",
];

/// Where a command may read without asking. All paths are without links.
pub struct Zones<'a> {
    pub project: &'a str,
    /// The folder the line starts in.
    pub start: &'a str,
    /// The line runs as `pinned_to_project` writes it.
    pub is_pinned: bool,
    /// Brand kits, graphic libraries and skills: read, never written.
    pub sanctioned: &'a [String],
    pub is_readable: &'a dyn Fn(&str) -> bool,
    /// Another project's folder and media, which are only listed.
    pub is_listable: &'a dyn Fn(&str) -> bool,
    /// Where a copy or a new folder may land, of the places in the project.
    pub is_writable: &'a dyn Fn(&str) -> bool,
    /// Hears of each place that a copy or a new folder lands in.
    pub writes: &'a dyn Fn(&str),
    pub names: &'a dyn Fn(&str) -> Option<Vec<String>>,
}

/// A path without links, given where it is read from. Nothing in the path is for the shell to change.
type Real<'a> = &'a dyn Fn(&str, &str) -> String;

/// Signs the shell turns into names of files.
pub(super) fn has_glob_or_home(text: &str) -> bool {
    text.contains(['*', '?', '[', ']', '{', '}', '~'])
}

/// A path written out, with nothing for the shell to change and no way up.
pub(super) fn is_plain(path: &str) -> bool {
    let is_changed = path.contains(['*', '?', '[', ']', '{', '}', '=', '\\', '$', '`']);
    let is_up = path.split('/').any(|part| part == "..");
    !path.is_empty() && !path.starts_with('~') && !is_changed && !is_up
}

/// The pieces of a line that aren't plain reads, in order. `the line` stands for syntax around them.
/// Relative paths are judged from the folder it starts in. Only a pinned line surely starts there and
/// ends when a `cd` fails.
pub fn not_reads(line: &str, real: Real, zones: &Zones) -> Vec<String> {
    let judged = escaped_spaces(trim(line)).map(|line| without_harmless_redirects(&line));
    let judged = judged.filter(|line| !trim(line).is_empty() && !has_syntax(line));
    let Some(judged) = judged else {
        return pieces_with_syntax(line, real, zones);
    };
    let Some(commands) = commands(&judged) else {
        return vec![WHOLE_LINE.to_string()];
    };
    let mut found = Vec::new();
    let mut folder = zones.start.to_string();
    for stages in &commands {
        match judge(stages, &folder, real, zones) {
            Verdict::Read => {}
            Verdict::Enters(_) if !zones.is_pinned && !is_sure_to_enter(stages, &judged) => {
                found.push(stages.join(" | "));
            }
            Verdict::Enters(entered) => folder = entered,
            Verdict::NotRead(pieces) => found.extend(pieces),
        }
    }
    let has_odd_ends = !zones.is_pinned && trim(line) != line.trim_matches([' ', '\t', '\n']);
    if found.is_empty() && (has_odd_ends || !is_plain_text(&judged)) {
        return vec![WHOLE_LINE.to_string()];
    }
    let as_typed = |piece: String| piece.replace(ESCAPED_SPACE, "\\ ");
    found.into_iter().map(as_typed).collect()
}

/// CDPATH can lead a relative `cd` elsewhere, and after one that fails only `&&` ends the line.
fn is_sure_to_enter(cd: &[String], line: &str) -> bool {
    let words = cd.first().map(|cd| words(cd)).unwrap_or_default();
    let is_absolute = words.get(1).is_some_and(|to| to.starts_with('/'));
    is_absolute && !blanked(line).contains([';', '\n'])
}

fn has_syntax(line: &str) -> bool {
    SYNTAX.is_match(&blanked(line))
}

fn pieces_with_syntax(line: &str, real: Real, zones: &Zones) -> Vec<String> {
    let is_not_read = |piece: &String| {
        if ["done", "fi", "esac", "then", "else", "do"].contains(&piece.as_str()) {
            return false;
        }
        let judged = escaped_spaces(piece).map(|piece| without_harmless_redirects(&piece));
        judged.is_none_or(|judged| {
            has_syntax(&judged) || !not_reads_of_piece(piece, line, real, zones).is_empty()
        })
    };
    let mut pieces = segments(&without_here_documents(line));
    pieces.retain(is_not_read);
    match pieces.is_empty() {
        true => vec![WHOLE_LINE.to_string()],
        false => pieces,
    }
}

/// A piece that is the whole line again would be asked about forever.
fn not_reads_of_piece(piece: &str, line: &str, real: Real, zones: &Zones) -> Vec<String> {
    match piece == line {
        true => vec![piece.to_string()],
        false => not_reads(piece, real, zones),
    }
}

/// The line with each `\ ` outside quotes as one sign, or none when it has another `\`.
fn escaped_spaces(line: &str) -> Option<String> {
    let mut kept = String::with_capacity(line.len());
    let mut quote = None;
    let mut signs = line.chars();
    while let Some(sign) = signs.next() {
        match (sign, quote) {
            (ESCAPED_SPACE, _) | ('\\', Some('"')) => return None,
            ('\\', None) => {
                if signs.next() != Some(' ') {
                    return None;
                }
                kept.push(ESCAPED_SPACE);
                continue;
            }
            ('\'' | '"', None) => quote = Some(sign),
            (sign, Some(open)) if sign == open => quote = None,
            _ => {}
        }
        kept.push(sign);
    }
    Some(kept)
}

fn without_harmless_redirects(line: &str) -> String {
    let mut kept = String::with_capacity(line.len());
    let mut quote = None;
    let mut before = ' ';
    let mut rest = line;
    while let Some(sign) = rest.chars().next() {
        if quote.is_none()
            && is_white_space(before)
            && let Some(after) = after_harmless_redirect(rest)
        {
            before = '1';
            rest = after;
            continue;
        }
        match quote {
            Some(open) if sign == open => quote = None,
            None if sign == '\'' || sign == '"' => quote = Some(sign),
            _ => {}
        }
        kept.push(sign);
        before = sign;
        rest = &rest[sign.len_utf8()..];
    }
    kept
}

fn after_harmless_redirect(line: &str) -> Option<&str> {
    let ends = |rest: &str| {
        let next = rest.chars().next();
        next.is_none_or(|next| is_white_space(next) || matches!(next, ';' | '|' | '&'))
    };
    let mut rests = HARMLESS_REDIRECTS
        .iter()
        .map(|word| line.strip_prefix(word));
    rests.find_map(|rest| rest.filter(|rest| ends(rest)))
}

/// A script written with `cat > x <<'EOF'` is one piece, not one for each line.
fn without_here_documents(line: &str) -> String {
    let mut kept = Vec::new();
    let mut end: Option<(String, bool)> = None;
    for line in line.split('\n') {
        if let Some((word, has_tabs)) = &end {
            let line = if *has_tabs {
                line.trim_start_matches('\t')
            } else {
                line
            };
            if line == word {
                end = None;
            }
            continue;
        }
        kept.push(line);
        end = HERE_DOCUMENT.captures(line).and_then(|document| {
            let word = document.get(2).or(document.get(3)).or(document.get(4))?;
            Some((word.as_str().to_string(), &document[1] == "-"))
        });
    }
    kept.join("\n")
}

/// The commands of a line, each with the stages of its pipe. None when something other than `;`,
/// `&&` and line ends joins them, or when there are too many.
fn commands(line: &str) -> Option<Vec<Vec<String>>> {
    let mut commands = Vec::new();
    let mut stages: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut quote = None;
    let mut signs = line.chars().peekable();
    while let Some(sign) = signs.next() {
        match (sign, quote) {
            (sign, Some(open)) => {
                current.push(sign);
                if sign == open {
                    quote = None;
                }
            }
            ('\'' | '"', None) => {
                quote = Some(sign);
                current.push(sign);
            }
            ('|', None) => {
                if signs.peek() == Some(&'|') {
                    return None;
                }
                stages.push(take(&mut current));
            }
            (';' | '\n' | '&', None) => {
                if sign == '&' && signs.next() != Some('&') {
                    return None;
                }
                stages.push(take(&mut current));
                commands.push(std::mem::take(&mut stages));
            }
            (sign, None) => current.push(sign),
        }
    }
    stages.push(take(&mut current));
    commands.push(stages);
    let is_nothing = |stages: &Vec<String>| stages.len() == 1 && stages[0].is_empty();
    if commands.len() > 1 && commands.last().is_some_and(is_nothing) {
        commands.pop();
    }
    let is_odd =
        |stages: &Vec<String>| stages.len() > MOST_STAGES || stages.iter().any(String::is_empty);
    let is_readable = quote.is_none() && commands.len() <= MOST_COMMANDS;
    (is_readable && !commands.iter().any(is_odd)).then_some(commands)
}

fn take(current: &mut String) -> String {
    let taken = trim(current).to_string();
    current.clear();
    taken
}

enum Verdict {
    Read,
    Enters(String),
    NotRead(Vec<String>),
}

fn judge(stages: &[String], folder: &str, real: Real, zones: &Zones) -> Verdict {
    let not_read = || Verdict::NotRead(vec![stages.join(" | ")]);
    let Some((command, filters)) = stages.split_first() else {
        return Verdict::Read;
    };
    let Ok(words) = simple_with_quotes(command) else {
        return not_read();
    };
    let words: Vec<String> = words
        .iter()
        .map(|word| word.replace(ESCAPED_SPACE, " "))
        .collect();
    let (name, args) = match words.split_first() {
        Some((name, args)) => (name.as_str(), args),
        None => ("", &[][..]),
    };
    if !filters.is_empty() && ["cd", "mkdir", "pwd", "cp"].contains(&name) {
        return not_read();
    }
    let others: Vec<String> = filters
        .iter()
        .filter(|filter| !is_pure_filter(filter))
        .cloned()
        .collect();
    if !others.is_empty() {
        return Verdict::NotRead(others);
    }
    let from_here = |path: &str| real(path, folder);
    if name == "cd" {
        return entered(args, &from_here, zones).map_or_else(not_read, Verdict::Enters);
    }
    let is_read = match name {
        "echo" => !args.iter().any(|arg| has_glob_or_home(arg)),
        "pwd" => args.is_empty(),
        "cp" => copy::is_into_project(args, &from_here, zones),
        "grep" if has_glob_or_home(&unquoted(command)) => false,
        name => is_allowed(name, args, &from_here, zones),
    };
    if is_read { Verdict::Read } else { not_read() }
}

/// The folder a `cd` leads to, if the agent may read there. No `..`: after a link the shell goes
/// back up the link's own path.
fn entered(args: &[String], real: &dyn Fn(&str) -> String, zones: &Zones) -> Option<String> {
    let [to] = args else { return None };
    let is_odd = to.starts_with(['-', '+', '~'])
        || to.starts_with("$HOME")
        || to.contains(['*', '?', '[', ']', '{', '}', '='])
        || to.split('/').any(|part| part == "..");
    if is_odd {
        return None;
    }
    let to = real(to);
    (zones.may_read(&to) || (zones.is_listable)(&to)).then_some(to)
}

impl Zones<'_> {
    fn may_read(&self, path: &str) -> bool {
        inside(path, self.project)
            || self.sanctioned.iter().any(|folder| inside(path, folder))
            || (self.is_readable)(path)
    }

    pub(super) fn may_write(&self, path: &str) -> bool {
        inside(path, self.project) && !is_owned(path, self.project) && (self.is_writable)(path)
    }
}

/// Reads of paths in the zones, and `mkdir` in the project, each only with options that name no
/// other file.
fn is_allowed(name: &str, args: &[String], real: &dyn Fn(&str) -> String, zones: &Zones) -> bool {
    let may_read = |path: &str| is_plain(path) && zones.may_read(&real(path));
    match name {
        "grep" => files_of_grep(args)
            .is_some_and(|files| !files.is_empty() && files.iter().all(|file| may_read(file))),
        "wc" => {
            let is_option = |arg: &&String| WC_OPTIONS.contains(&arg.as_str());
            let files: Vec<&String> = args.iter().filter(|arg| !is_option(arg)).collect();
            let is_fine = |file: &&String| !file.starts_with('-') && may_read(file);
            !files.is_empty() && files.iter().all(is_fine)
        }
        "mkdir" => paths_of(args, &["-p"]).is_some_and(|paths| {
            !paths.is_empty() && paths.iter().all(|path| may_make(path, real, zones))
        }),
        "ls" => paths_of(args, &LS_OPTIONS).is_some_and(|paths| {
            let may_list = |path: &str| is_plain(path) && (zones.is_listable)(&real(path));
            paths.iter().all(|path| may_read(path) || may_list(path))
        }),
        "head" | "tail" => {
            paths_of(args, &["-n", "-c"]).is_some_and(|paths| paths.iter().all(|it| may_read(it)))
        }
        "cat" | "stat" => {
            paths_of(args, &[]).is_some_and(|paths| paths.iter().all(|it| may_read(it)))
        }
        _ => false,
    }
}

fn may_make(path: &str, real: &dyn Fn(&str) -> String, zones: &Zones) -> bool {
    if !is_plain(path) {
        return false;
    }
    let path = real(path);
    let may_write = path != zones.project && zones.may_write(&path);
    if may_write {
        (zones.writes)(&path);
    }
    may_write
}

/// The words that are no options, or none when an option isn't among the given ones. A count
/// follows `-n` and `-c`.
fn paths_of<'a>(args: &'a [String], options: &[&str]) -> Option<Vec<&'a str>> {
    let mut paths = Vec::new();
    let mut args = args.iter().map(String::as_str);
    while let Some(arg) = args.next() {
        if !arg.starts_with('-') {
            paths.push(arg);
            continue;
        }
        if !options.contains(&arg) {
            return None;
        }
        let is_counting = arg == "-n" || arg == "-c";
        if is_counting && !COUNT.is_match(args.next().unwrap_or_default()) {
            return None;
        }
    }
    Some(paths)
}

/// The files a `grep` reads, or none for an option that could read more. With an `-e` every other
/// word is a file, else the first one is the pattern.
fn files_of_grep(args: &[String]) -> Option<Vec<&str>> {
    let mut words = Vec::new();
    let mut has_pattern = false;
    let mut args = args.iter().map(String::as_str);
    while let Some(arg) = args.next() {
        match arg {
            "-e" => {
                args.next()?;
                has_pattern = true;
            }
            "-m" | "-A" | "-B" | "-C" => {
                if !COUNT.is_match(args.next()?) {
                    return None;
                }
            }
            arg if GREP_OPTIONS.is_match(arg) => {}
            arg if arg.starts_with('-') => return None,
            arg => words.push(arg),
        }
    }
    if !has_pattern && !words.is_empty() {
        words.remove(0);
    }
    Some(words)
}

/// The line as it was judged: from the project, whatever folder the agent's shell is in, and in a
/// shell without the user's aliases, functions and options. A `cd` that fails ends it, or the reads
/// after it would run from the folder before.
pub fn pinned_to_project(line: &str, project: &str) -> String {
    let project = quoted(project);
    let line = trim(line);
    let script = format!(
        "cd {project} || exit 1\nunset CDPATH; cd() {{ command cd \"$@\" || exit 1; }}\n{line}"
    );
    format!("/bin/sh -c {}", quoted(&script))
}

fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}
