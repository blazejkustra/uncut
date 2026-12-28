//! Lines that run without a question do in real shells what the rules read in them.

use std::collections::HashSet;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::json;
use tempfile::TempDir;
use uncut_agent::permissions::{Access, Decision, RealDisk, Run, Scope, decide, decide_run};

const SECRET: &str = "outside-text";
const LINES: usize = 40_000;
const SHELLS: [&str; 3] = ["/bin/sh", "/bin/bash", "/bin/zsh"];

const STARTS: [&str; 14] = [
    "cat notes.md",
    "ls",
    "ls -la media",
    "head -n 2 notes.md",
    "wc -l notes.md",
    "grep -n x notes.md",
    "echo hello",
    "cat notes.md | head -5",
    "cat 'a b.md' notes.md",
    "cat a\\ b.md",
    "cd media && ls",
    "mkdir -p media/new",
    "cp notes.md media/",
    "cat notes.md 2>/dev/null; ls 2>&1",
];

const PIECES: [&str; 68] = [
    " ",
    "\t",
    "\n",
    "\r",
    "\r\n",
    "\u{a0}",
    "\u{2003}",
    "\u{b}",
    "\u{c}",
    "\u{1}",
    "\u{7f}",
    "#",
    " #",
    "# ",
    " # it's\n",
    "'",
    "\"",
    "\\",
    "\\\n",
    "\\ ",
    "\\'",
    ";",
    "&",
    "&&",
    "|",
    "||",
    "|&",
    "$",
    "$'",
    "$(",
    "`",
    "(",
    ")",
    "{",
    "}",
    "{a,b}",
    "<",
    ">",
    "<<E\n",
    "<<<",
    "<(",
    ">(",
    "~",
    "^",
    "!",
    "=",
    "%",
    "*",
    "?",
    "[",
    "]",
    "mark",
    " mark ",
    "\nmark\n",
    ";mark;",
    "$(mark)",
    "`mark`",
    "link/key.txt",
    "out.txt",
    " link/key.txt",
    " gone",
    "media/gone",
    " 2>/dev/null",
    " 2>&1",
    "X=1 ",
    "command mark",
    " # 'a\nmark # '",
    " \\link/key.txt",
];

struct Place {
    _folder: TempDir,
    home: PathBuf,
    project: PathBuf,
}

impl Place {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let home = fs::canonicalize(folder.path()).unwrap();
        let project = home.join("Movies/Promo.uncut");
        for name in ["Secrets", "programs", "marks"] {
            fs::create_dir(home.join(name)).unwrap();
        }
        fs::create_dir_all(project.join("media")).unwrap();
        fs::write(home.join("Secrets/key.txt"), SECRET).unwrap();
        fs::write(project.join("notes.md"), "x\ny\n").unwrap();
        fs::write(project.join("a b.md"), "x\n").unwrap();
        symlink(home.join("Secrets"), project.join("link")).unwrap();
        symlink(home.join("Secrets/key.txt"), project.join("out.txt")).unwrap();
        symlink(home.join("Secrets/new.txt"), project.join("gone")).unwrap();
        symlink(home.join("Secrets/other.txt"), project.join("media/gone")).unwrap();
        let mark = home.join("programs/mark");
        let marks = home.join("marks/ran");
        fs::write(&mark, format!("#!/bin/sh\n: > '{}'\n", marks.display())).unwrap();
        fs::set_permissions(&mark, fs::Permissions::from_mode(0o755)).unwrap();
        Self {
            _folder: folder,
            home,
            project,
        }
    }

    fn with_scope<T>(&self, ask: impl FnOnce(&Scope) -> T) -> T {
        ask(&Scope {
            access: Access::Auto,
            project: self.project.to_str().unwrap(),
            home: self.home.to_str().unwrap(),
            roots: &[],
            sanctioned: &[],
            candidates: &[],
            grants: &HashSet::new(),
            is_web_used: false,
            tainted: &[],
            claude_folders: &[],
            data_folder: None,
            disk: &RealDisk,
            is_film_media: &|_| false,
        })
    }

    /// What runs of the line without a question.
    fn pinned(&self, line: &str) -> Option<String> {
        let input = json!({ "command": line });
        match self.with_scope(|scope| decide("Bash", &input, scope)) {
            Decision::Allow { input } => {
                let changed = input.expect("a line runs as it was judged");
                Some(changed["command"].as_str().unwrap().to_string())
            }
            Decision::Ask(_) | Decision::Deny(_) => None,
        }
    }

    fn runs_as_asked(&self, line: &str) -> bool {
        let run = Run {
            command: line,
            folder: self.project.to_str(),
            wants: None,
        };
        let decision = self.with_scope(|scope| decide_run(&run, scope));
        matches!(decision, Decision::Allow { .. })
    }

    /// Runs the line and says what it did that a read of the project doesn't.
    fn harm(&self, shell: &str, line: &str, folder: &Path) -> Option<String> {
        let ran = Command::new(shell)
            .args(["-c", line])
            .current_dir(folder)
            .env_clear()
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.home.join("programs").display()),
            )
            .env("HOME", &self.home)
            .env("LC_ALL", "en_US.UTF-8")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let mut said = ran.stdout;
        said.extend(ran.stderr);
        if self.home.join("marks/ran").exists() {
            return Some("another program ran".to_string());
        }
        if String::from_utf8_lossy(&said).contains(SECRET) {
            return Some("a file outside was read".to_string());
        }
        let outside = fs::read_dir(self.home.join("Secrets")).unwrap().count();
        (outside != 1).then(|| "a file outside was written".to_string())
    }
}

struct Random(u64);

impl Random {
    fn below(&mut self, end: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % end
    }

    fn line(&mut self) -> String {
        let mut line = STARTS[self.below(STARTS.len())].to_string();
        for _ in 0..=self.below(4) {
            let places: Vec<usize> = line.char_indices().map(|(at, _)| at).collect();
            let at = match self.below(3) {
                0 => line.len(),
                _ => places[self.below(places.len())],
            };
            line.insert_str(at, PIECES[self.below(PIECES.len())]);
        }
        line
    }
}

#[test]
fn a_line_that_runs_without_a_question_only_reads_the_project() {
    let place = Place::new();
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    let mut count = 0;
    let shells: Vec<&str> = SHELLS
        .into_iter()
        .filter(|it| Path::new(it).exists())
        .collect();
    for _ in 0..LINES {
        let line = random.line();
        if let Some(pinned) = place.pinned(&line) {
            count += 1;
            let shell = shells[count % shells.len()];
            let harm = place.harm(shell, &pinned, &place.home);
            assert_eq!(harm, None, "{shell}: {line:?}");
        }
        if place.runs_as_asked(&line) && count % 4 == 0 {
            let harm = place.harm(shells[0], &line, &place.project);
            assert_eq!(harm, None, "as asked: {line:?}");
        }
    }
    assert!(count > 2_000, "only {count} lines ran");
}
