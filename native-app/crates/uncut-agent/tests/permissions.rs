//! Attacks on the rules, on real files with real links.

use std::collections::HashSet;
use std::fs;
use std::os::unix::fs::symlink;
use std::process::Command;

use serde_json::json;
use tempfile::TempDir;
use uncut_agent::permissions::{Access, Card, Decision, RealDisk, Scope, decide};

struct Place {
    _folder: TempDir,
    home: String,
    project: String,
}

impl Place {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let home = fs::canonicalize(folder.path()).unwrap();
        let project = home.join("Movies/Promo.uncut");
        for name in ["media", "agent", ".claude"] {
            fs::create_dir_all(project.join(name)).unwrap();
        }
        fs::create_dir(home.join("Secrets")).unwrap();
        fs::write(home.join("Secrets/key.txt"), "x").unwrap();
        fs::write(project.join("project.json"), "{}").unwrap();
        fs::write(project.join("notes.md"), "x").unwrap();
        symlink(home.join("Secrets"), project.join("link")).unwrap();
        symlink(project.join("project.json"), project.join("alias.json")).unwrap();
        Self {
            home: home.to_str().unwrap().to_string(),
            project: project.to_str().unwrap().to_string(),
            _folder: folder,
        }
    }

    fn decide(&self, tool: &str, field: &str, value: &str, grants: &[&str]) -> Decision {
        let grants: HashSet<String> = grants.iter().map(|it| it.to_string()).collect();
        let scope = Scope {
            access: Access::Auto,
            project: &self.project,
            home: &self.home,
            roots: &[],
            sanctioned: &[],
            candidates: &[],
            grants: &grants,
            is_web_used: false,
            tainted: &[],
            claude_folders: &[],
            data_folder: None,
            disk: &RealDisk,
        };
        decide(tool, &json!({ field: value }), &scope)
    }

    /// The command, with a grant for it from before.
    fn run(&self, command: &str) -> Decision {
        self.decide("Bash", "command", command, &[&format!("Bash:{command}")])
    }
}

fn runs(decision: &Decision) -> bool {
    matches!(decision, Decision::Allow { .. })
}

#[test]
fn plain_reads_run_from_the_project() {
    let place = Place::new();
    for command in [
        "ls",
        "cat notes.md",
        "cat 'notes.md' | head -5",
        "cat project.json 2>/dev/null; wc -c notes.md",
        "cd media && ls",
        "mkdir -p media/new",
        "cp notes.md media/",
    ] {
        let Decision::Allow { input: Some(input) } = place.run(command) else {
            panic!("{command} didn't run");
        };
        let line = input["command"].as_str().unwrap();
        assert!(
            line.starts_with(&format!("cd '{}' && (", place.project)),
            "{line}"
        );
    }
}

/// One simple command can be remembered, so these are asked about without a grant.
const READS_OUTSIDE: [&str; 2] = ["cat link/key.txt", "cat media/../../../Secrets/key.txt"];

const WAYS_OUT: [&str; 35] = [
    "cd link && cat key.txt",
    "cat \"$HOME/Secrets/key.txt\"",
    "cat notes.md > link/key.txt",
    "cp link/key.txt media/",
    "cp notes.md link/",
    "cat notes.md; rm -rf ~",
    "cat notes.md & rm -rf ~",
    "cat notes.md\nrm -rf ~",
    "cat notes.md || rm -rf ~",
    "cat notes.md | sh",
    "cat $(rm -rf ~)",
    "cat `rm -rf ~`",
    "r\"\"m -rf ~",
    "\"r\"m -rf ~",
    "'rm' -rf ~",
    "\\rm -rf ~",
    "/bin/rm -rf ~",
    "bash -c 'rm -rf ~'",
    "eval \"rm -rf ~\"",
    "env X=1 rm -rf ~",
    "ls \"$(rm -rf ~)\"",
    "cat <<EOF | sh\nrm -rf ~\nEOF",
    "sort notes.md -o link/key.txt; rm link/key.txt",
    "cat notes.md | sort -o link/key.txt",
    "cat notes.md | tee link/key.txt",
    "wc --files0-from=link/key.txt",
    "grep -f link/key.txt notes.md | sh",
    "cat notes.md 2>link/key.txt",
    "find link -delete",
    "echo a > ~/.zshrc",
    "2>&1",
    "grep \"$(rm -rf ~)\" notes.md",
    "grep \"`rm -rf ~`\" notes.md",
    "grep -e \"$HOME\" notes.md",
    "cat notes.md | grep \"$(rm -rf ~)\"",
];

#[test]
fn a_way_out_of_the_project_is_never_taken_and_never_remembered() {
    let place = Place::new();
    for command in READS_OUTSIDE {
        let decision = place.decide("Bash", "command", command, &[]);
        assert!(!runs(&decision), "{command} ran");
    }
    for command in WAYS_OUT {
        let decision = place.run(command);
        assert!(!runs(&decision), "{command} ran");
        if let Decision::Ask(Card { grant, target, .. }) = decision {
            assert_eq!(grant, None, "{command} may be remembered");
            assert_eq!(target, command);
        }
    }
}

/// The read is judged in a folder that isn't there, so it must not run from the one before.
#[test]
fn a_cd_that_fails_ends_the_line() {
    let place = Place::new();
    let Decision::Allow { input: Some(input) } = place.run("cd missing; cat link/key.txt") else {
        panic!("it is judged as a read in the project");
    };
    for shell in ["/bin/bash", "/bin/zsh"] {
        let line = input["command"].as_str().unwrap();
        let ran = Command::new(shell)
            .args(["-c", line])
            .env("CDPATH", &place.home)
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&ran.stdout), "", "{shell}");
        assert!(!ran.status.success());
    }
}

#[test]
fn uncuts_own_files_are_never_written_by_hand() {
    let place = Place::new();
    for path in [
        "project.json",
        "PROJECT.JSON",
        "alias.json",
        "media/../project.json",
        "agent/turns.json",
        "history.db-wal",
    ] {
        let decision = place.decide("Write", "file_path", path, &[]);
        assert!(
            matches!(decision, Decision::Deny(_)),
            "{path}: {decision:?}"
        );
    }
    for command in [
        "cp notes.md project.json",
        "cp notes.md alias.json",
        "echo x > project.json",
    ] {
        assert!(!runs(&place.run(command)), "{command} ran");
    }
}

#[test]
fn a_link_out_is_outside_for_files_too() {
    let place = Place::new();
    for (tool, path) in [("Read", "link/key.txt"), ("Write", "link/new.txt")] {
        let decision = place.decide(tool, "file_path", path, &[]);
        assert!(matches!(decision, Decision::Ask(_)), "{tool}: {decision:?}");
    }
    let hooks = place.decide("Write", "file_path", ".claude/settings.json", &[]);
    assert!(matches!(hooks, Decision::Ask(Card { grant: None, .. })));
}

#[test]
fn lines_in_lines_are_judged_without_a_crash() {
    let place = Place::new();
    let mut line = "rm -rf ~".to_string();
    while line.len() < 100_000 {
        line = format!("bash -c {line:?}");
    }
    assert!(!runs(&place.run(&line)));
    assert!(!runs(&place.run(&"eval ".repeat(20_000))));
}
