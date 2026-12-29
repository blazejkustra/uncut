//! Attacks on the rules, on real files with real links.

use std::collections::HashSet;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::Command;

use serde_json::json;
use tempfile::TempDir;
use uncut_agent::permissions::{Access, Card, Decision, RealDisk, Run, Scope, decide, decide_run};

struct Place {
    _folder: TempDir,
    home: String,
    project: String,
}

impl Place {
    fn new() -> Self {
        Self::called("Promo.uncut")
    }

    fn called(name: &str) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let home = fs::canonicalize(folder.path()).unwrap();
        let project = home.join("Movies").join(name);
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
        self.with_scope(grants, |scope| {
            decide(tool, &json!({ field: value }), scope)
        })
    }

    fn with_scope(&self, grants: &[&str], ask: impl FnOnce(&Scope) -> Decision) -> Decision {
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
            is_film_media: &|_| false,
        };
        ask(&scope)
    }

    /// The command as it is, in a folder of its own.
    fn run_in(&self, folder: Option<&str>, command: &str, grants: &[&str]) -> Decision {
        let run = Run {
            command,
            folder,
            wants: None,
        };
        self.with_scope(grants, |scope| decide_run(&run, scope))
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
        let start = format!(r"/bin/sh -c 'cd '\''{}'\'' || exit 1", place.project);
        assert!(line.starts_with(&start), "{line}");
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

/// Claude Code's shell has the user's aliases and functions.
#[test]
fn a_read_runs_without_the_users_aliases_and_functions() {
    let place = Place::new();
    let Decision::Allow { input: Some(input) } = place.run("cat notes.md; cd media") else {
        panic!("it is a read in the project");
    };
    let line = input["command"].as_str().unwrap();
    for shell in ["/bin/bash", "/bin/zsh"] {
        for own in [
            "alias cd='echo cd' cat='echo cat' command='echo command' unset='echo unset' exit='echo exit'",
            "cd() { echo cd; }; cat() { echo cat; }; command() { echo command; }",
        ] {
            let aliases = "[ -z \"$BASH_VERSION\" ] || shopt -s expand_aliases";
            let script = format!("{aliases}\n{own}\neval \"$1\"");
            let ran = Command::new(shell)
                .args(["-c", &script, "shell", line])
                .output();
            let ran = ran.unwrap();
            assert_eq!(String::from_utf8_lossy(&ran.stdout), "x", "{shell}: {own}");
        }
    }
}

#[test]
fn a_quote_in_the_projects_name_stays_in_it() {
    let place = Place::called("it's $(here).uncut");
    let Decision::Allow { input: Some(input) } = place.run("cat 'notes.md'") else {
        panic!("it is a read in the project");
    };
    let line = input["command"].as_str().unwrap();
    let ran = Command::new("/bin/zsh").args(["-c", line]).output();
    assert_eq!(String::from_utf8_lossy(&ran.unwrap().stdout), "x");
}

/// git, editors, shells and agents read them, and run what some of them name.
#[test]
fn a_file_that_starts_with_a_dot_is_asked_about() {
    let place = Place::new();
    for path in [
        ".codex/config.toml",
        ".codex/hooks.json",
        ".agents/skills/x/SKILL.md",
        ".mcp.json",
        ".git/config",
        ".git/hooks/post-commit",
        ".envrc",
        ".vscode/tasks.json",
        "media/.git/config",
        "media/../.envrc",
    ] {
        for tool in ["Write", "Edit"] {
            let decision = place.decide(tool, "file_path", path, &[]);
            assert!(matches!(decision, Decision::Ask(_)), "{path}: {decision:?}");
        }
    }
    for path in ["notes.txt", "graphics/a.js", ".cache/work/.x/a.txt"] {
        assert!(
            runs(&place.decide("Write", "file_path", path, &[])),
            "{path}"
        );
    }
    for command in [
        "mkdir .git",
        "mkdir -p .codex && cp notes.md .codex/config.toml",
        "cp notes.md .mcp.json",
        "cp notes.md .envrc",
        "cp notes.md media/.envrc",
        "cp -p notes.md .git/hooks/post-commit",
        "cat notes.md; cp notes.md .git/config",
    ] {
        let decision = place.decide("Bash", "command", command, &[]);
        assert!(
            matches!(decision, Decision::Ask(_)),
            "{command}: {decision:?}"
        );
    }
    for command in ["cat .git/config", "ls -la .codex", "cp notes.md media/"] {
        assert!(
            runs(&place.decide("Bash", "command", command, &[])),
            "{command}"
        );
    }
}

#[test]
fn a_yes_for_a_file_with_a_dot_counts_for_it_alone() {
    let place = Place::new();
    let Decision::Ask(Card {
        grant: Some(grant),
        why: Some(_),
        ..
    }) = place.decide("Write", "file_path", ".envrc", &[])
    else {
        panic!("it can be remembered");
    };
    assert!(runs(&place.decide(
        "Write",
        "file_path",
        ".envrc",
        &[&grant]
    )));
    assert!(!runs(&place.decide(
        "Write",
        "file_path",
        ".mcp.json",
        &[&grant]
    )));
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
        "hi\u{17f}tory.db",
        "hi\u{fb06}ory.db",
        "agent/turn\u{17f}.json",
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

#[test]
fn a_line_that_shells_may_read_in_another_way_is_asked_about() {
    let place = Place::new();
    for command in [
        "cat notes.md # it's\nrm -rf ~ # '",
        "cat notes.md #\"\nrm -rf ~ #\"",
        "# '\nrm -rf ~\n'",
        "ls #",
        "cat notes.md\u{a0}rm",
        "cat notes.md\rrm -rf ~",
        "cat notes.md\u{b}link/key.txt",
        "cat not^x",
        "cat link/key.txt~x",
        "cat notes#",
        "cat $'notes.md'",
        "cat <(rm -rf ~)",
        "cat notes.md >(rm -rf ~)",
        "cat {notes.md,link/key.txt}",
        "cat \\\nlink/key.txt",
        "X=1 cat notes.md",
        "PATH=media cat notes.md",
        "command cat link/key.txt",
        "ls 'media\u{1b}'",
        "coproc cat notes.md",
        "time cat notes.md",
        "! cat notes.md",
    ] {
        assert!(
            !runs(&place.decide("Bash", "command", command, &[])),
            "{command:?} ran"
        );
        assert!(
            !runs(&place.run_in(Some(&place.project), command, &[])),
            "{command:?} ran"
        );
    }
}

fn link_out(place: &Place, from: &str, to: &str) {
    symlink(to, Path::new(&place.project).join(from)).unwrap();
}

#[test]
fn a_link_to_what_is_not_there_yet_leads_outside() {
    let place = Place::new();
    let secrets = format!("{}/Secrets", place.home);
    link_out(&place, "gone", &format!("{secrets}/new.txt"));
    link_out(&place, "media/chained", "../gone");
    link_out(&place, "gone-folder", &format!("{secrets}/new"));
    link_out(&place, "up", "../../Secrets/other");
    link_out(&place, "through", "link/deep/../../key.txt");
    link_out(&place, " blank", &format!("{secrets}/new.txt"));
    link_out(&place, "media/notes.md", &format!("{secrets}/notes.md"));
    for path in [
        "gone",
        "media/chained",
        "gone-folder/deep/a.txt",
        "up",
        "through",
        " blank",
        "media/notes.md",
        "link/../key.txt",
    ] {
        let decision = place.decide("Write", "file_path", path, &[]);
        assert!(!runs(&decision), "{path} was written");
        let copy = format!("cp project.json '{path}'");
        assert!(
            !runs(&place.decide("Bash", "command", &copy, &[])),
            "{copy} ran"
        );
    }
    for command in [
        "cp notes.md media/",
        "mkdir gone-folder/a",
        "mkdir -p up/a",
        "cp *.md media",
    ] {
        assert!(
            !runs(&place.decide("Bash", "command", command, &[])),
            "{command} ran"
        );
    }
}

#[test]
fn a_link_to_a_new_file_of_the_project_stays_inside() {
    let place = Place::new();
    link_out(&place, "latest", "media/new.txt");
    link_out(&place, "own", "agent/new.json");
    assert!(runs(&place.decide("Write", "file_path", "latest", &[])));
    let own = place.decide("Write", "file_path", "own", &[]);
    assert!(matches!(own, Decision::Deny(_)), "{own:?}");
}

#[test]
fn links_that_lead_to_each_other_are_judged_by_their_name() {
    let place = Place::new();
    link_out(&place, "round", "media/about");
    link_out(&place, "media/about", "../round");
    fs::create_dir_all(format!("{}/Secrets", place.home)).unwrap();
    symlink("round", format!("{}/Secrets/round", place.home)).unwrap();
    link_out(&place, "secrets", &format!("{}/Secrets", place.home));
    assert!(runs(&place.decide("Read", "file_path", "round", &[])));
    let outside = place.decide("Read", "file_path", "secrets/round", &[]);
    assert!(!runs(&outside), "{outside:?}");
}

#[test]
fn a_copy_into_a_claude_folder_is_asked_about_by_every_name() {
    let place = Place::new();
    link_out(&place, "tools", ".claude");
    for command in [
        "cp notes.md tools/settings.json",
        "mkdir tools/hooks",
        "cd tools && mkdir hooks",
        "cp notes.md .claude/x",
    ] {
        assert!(
            !runs(&place.decide("Bash", "command", command, &[])),
            "{command} ran"
        );
    }
}

#[test]
fn a_command_is_judged_in_the_folder_it_runs_in() {
    let place = Place::new();
    let secrets = format!("{}/Secrets", place.home);
    let link = format!("{}/link", place.project);
    let up = format!("{}/media/../../../Secrets", place.project);
    for folder in [secrets.as_str(), &link, &up, "media", "", "/"] {
        for command in ["cat key.txt", "ls", "make"] {
            let decision = place.run_in(Some(folder), command, &[&format!("Bash:{command}")]);
            let Decision::Ask(card) = decision else {
                panic!("{command} ran in {folder:?}");
            };
            assert_eq!(card.grant, None);
            assert_eq!(card.target, command);
        }
    }
    let shown = place.run_in(Some(&secrets), "cat key.txt", &[]);
    let Decision::Ask(Card { why: Some(why), .. }) = shown else {
        panic!("{shown:?}");
    };
    assert_eq!(why, "It runs in ~/Secrets, outside the project folder.");
    assert!(!runs(&place.run_in(None, "ls", &["Bash:ls"])));
    let wants = Run {
        command: "ls",
        folder: Some(&place.project),
        wants: Some("It asks to reach x.test over the network."),
    };
    assert!(!runs(
        &place.with_scope(&["Bash:ls"], |scope| decide_run(&wants, scope))
    ));
}

#[test]
fn a_command_in_a_folder_of_the_project_reads_from_there() {
    let place = Place::new();
    let media = format!("{}/media", place.project);
    link_out(
        &place,
        "media/key.txt",
        &format!("{}/Secrets/key.txt", place.home),
    );
    fs::write(Path::new(&place.project).join("key.txt"), "x").unwrap();
    assert!(runs(&place.run_in(
        Some(&place.project),
        "cat key.txt",
        &[]
    )));
    assert!(!runs(&place.run_in(Some(&media), "cat key.txt", &[])));
    let entered = format!("cd {media} && ls");
    assert!(runs(&place.run_in(Some(&place.project), &entered, &[])));
    for command in ["cd media && ls".to_string(), format!("cd {media}; ls")] {
        assert!(
            !runs(&place.run_in(Some(&place.project), &command, &[])),
            "{command} ran"
        );
    }
    let grants = ["Bash:touch x"];
    assert!(runs(&place.run_in(
        Some(&place.project),
        "touch x",
        &grants
    )));
    let Decision::Ask(Card {
        grant: Some(grant), ..
    }) = place.run_in(Some(&media), "touch x", &grants)
    else {
        panic!("a yes for one folder counted for another");
    };
    assert_eq!(grant, format!("Bash in {media}:touch x"));
    assert!(runs(&place.run_in(Some(&media), "touch x", &[&grant])));
}
