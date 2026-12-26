//! The programs that the app starts get an environment made for them, never the app's own: that one
//! holds the user's keys. Reads the source of every crate that is part of the app.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use syn::visit::{self, Visit};
use syn::{Attribute, Expr, ExprCall, ExprMethodCall, File, Item, ItemUse, Macro, UseTree};

/// They hand variables to a program with `give`, which clears the environment first: the user's own
/// Claude Code and Codex get what the user signs in with, and the login shell is asked for it.
const AGENT_STARTS: [&str; 4] = [
    "uncut-agent/src/claude_skills/find.rs",
    "uncut-agent/src/environment/shell.rs",
    "uncut-agent/src/team/start.rs",
    "uncut-server/src/generate/claude.rs",
];
const NOT_IN_THE_APP: [&str; 2] = ["judge", "xtask"];
const STARTS: [&str; 3] = ["spawn", "output", "status"];
const OTHER_WAYS: [&str; 7] = [
    "NSTask",
    "execv",
    "execve",
    "execvp",
    "fork",
    "posix_spawn",
    "posix_spawnp",
];

pub fn run(root: &Path) -> anyhow::Result<()> {
    let mut report = Report::default();
    let crates = root.join("crates");
    for folder in folders_of_the_app(&crates)? {
        let lib = ["src/lib.rs", "src/main.rs"].map(|file| folder.join(file));
        for start in lib.iter().filter(|file| file.is_file()) {
            read_module(start, &folder.join("src"), &crates, &mut report)?;
        }
    }
    for start in AGENT_STARTS {
        if !report.agent_starts.contains(start) {
            let problem = format!("{start}: gives no program the user's sign-in any more");
            report.problems.insert(problem);
        }
    }
    if report.problems.is_empty() {
        println!("check-children: ok, {} places start one", report.starts);
        return Ok(());
    }
    let problems: Vec<_> = report.problems.into_iter().collect();
    bail!(
        "Programs would get the app's environment:\n{}",
        problems.join("\n")
    )
}

#[derive(Default)]
struct Report {
    problems: BTreeSet<String>,
    agent_starts: BTreeSet<&'static str>,
    starts: usize,
}

fn folders_of_the_app(crates: &Path) -> anyhow::Result<Vec<PathBuf>> {
    let mut folders = Vec::new();
    for entry in fs::read_dir(crates)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.path().is_dir() && !NOT_IN_THE_APP.iter().any(|other| name.starts_with(other)) {
            folders.push(entry.path());
        }
    }
    Ok(folders)
}

/// Follows `mod` from file to file, so files that only tests have are left out.
fn read_module(
    file: &Path,
    below: &Path,
    crates: &Path,
    report: &mut Report,
) -> anyhow::Result<()> {
    let shown = file.strip_prefix(crates).unwrap_or(file);
    let shown = shown.to_string_lossy().into_owned();
    let source = fs::read_to_string(file).with_context(|| format!("reading {shown}"))?;
    let parsed = syn::parse_file(&source).with_context(|| format!("parsing {shown}"))?;
    check(&parsed, &shown, report);
    for module in modules_in(&parsed.items, Path::new("")) {
        let places = [
            below.join(&module).with_extension("rs"),
            below.join(&module).join("mod.rs"),
        ];
        let next = places.iter().find(|place| place.is_file());
        let next = next.with_context(|| format!("{shown}: no file for {}", module.display()))?;
        read_module(next, &below.join(&module), crates, report)?;
    }
    Ok(())
}

fn modules_in(items: &[Item], inside: &Path) -> Vec<PathBuf> {
    let mut modules = Vec::new();
    for item in items {
        let Item::Mod(module) = item else { continue };
        if is_only_for_tests(&module.attrs) {
            continue;
        }
        let path = inside.join(module.ident.to_string());
        match &module.content {
            Some((_, items)) => modules.extend(modules_in(items, &path)),
            None => modules.push(path),
        }
    }
    modules
}

fn is_only_for_tests(attributes: &[Attribute]) -> bool {
    attributes.iter().any(|attribute| {
        let Ok(list) = attribute.meta.require_list() else {
            return attribute.path().is_ident("test");
        };
        let condition = list.tokens.to_string();
        list.path.is_ident("cfg")
            && matches!(condition.as_str(), "test" | "feature = \"test-support\"")
    })
}

fn check(file: &File, shown: &str, report: &mut Report) {
    let agent_start = AGENT_STARTS.into_iter().find(|start| *start == shown);
    let mut reader = Reader {
        shown,
        agent_start,
        function: String::new(),
        waiting: false,
        report,
    };
    reader.visit_file(file);
}

struct Reader<'a> {
    shown: &'a str,
    agent_start: Option<&'static str>,
    function: String,
    /// A program was named, and its environment isn't cleared yet.
    waiting: bool,
    report: &'a mut Report,
}

impl Reader<'_> {
    fn add(&mut self, problem: &str) {
        let place = match self.function.as_str() {
            "" => self.shown.to_string(),
            function => format!("{}, {function}", self.shown),
        };
        self.report.problems.insert(format!("{place}: {problem}"));
    }

    fn in_function(&mut self, name: &syn::Ident, read: impl FnOnce(&mut Self)) {
        let outer = std::mem::replace(&mut self.function, name.to_string());
        let was_waiting = std::mem::take(&mut self.waiting);
        read(self);
        self.expect_cleared();
        self.function = outer;
        self.waiting = was_waiting;
    }

    fn expect_cleared(&mut self) {
        if std::mem::take(&mut self.waiting) {
            self.add("starts a program without clearing its environment first");
        }
    }
}

/// Calls are read in the order they are run: a method's receiver, then its arguments, then itself.
impl<'ast> Visit<'ast> for Reader<'_> {
    fn visit_item(&mut self, item: &'ast Item) {
        let attributes = match item {
            Item::Fn(one) => &one.attrs,
            Item::Impl(one) => &one.attrs,
            Item::Mod(one) => &one.attrs,
            _ => return visit::visit_item(self, item),
        };
        if !is_only_for_tests(attributes) {
            visit::visit_item(self, item);
        }
    }

    fn visit_item_fn(&mut self, function: &'ast syn::ItemFn) {
        self.in_function(&function.sig.ident, |reader| {
            visit::visit_item_fn(reader, function);
        });
    }

    fn visit_impl_item_fn(&mut self, function: &'ast syn::ImplItemFn) {
        if !is_only_for_tests(&function.attrs) {
            self.in_function(&function.sig.ident, |reader| {
                visit::visit_impl_item_fn(reader, function);
            });
        }
    }

    fn visit_item_use(&mut self, item: &'ast ItemUse) {
        if renames_command(&item.tree) {
            self.add("calls `Command` by another name, which this check can't follow");
        }
        visit::visit_item_use(self, item);
    }

    fn visit_expr_call(&mut self, call: &'ast ExprCall) {
        visit::visit_expr_call(self, call);
        let Expr::Path(called) = &*call.func else {
            return;
        };
        let names: Vec<_> = called.path.segments.iter().collect();
        let names: Vec<_> = names.iter().map(|part| part.ident.to_string()).collect();
        let names: Vec<_> = names.iter().map(String::as_str).collect();
        match names.as_slice() {
            [.., "Command", "new"] => {
                self.expect_cleared();
                self.waiting = true;
                self.report.starts += 1;
            }
            [.., "give"] if self.waiting => match self.agent_start {
                Some(start) => {
                    self.waiting = false;
                    self.report.agent_starts.insert(start);
                }
                None => self.add("gives a program what only the agent's programs may have"),
            },
            [.., "Group", "start"] => self.expect_cleared(),
            _ => {}
        }
    }

    fn visit_expr_method_call(&mut self, call: &'ast ExprMethodCall) {
        visit::visit_expr_method_call(self, call);
        let method = call.method.to_string();
        match method.as_str() {
            "env_clear" => self.waiting = false,
            "envs" if call.args.iter().any(is_whole_environment) => {
                self.add("gives a program the whole environment of the app");
            }
            name if STARTS.contains(&name) => self.expect_cleared(),
            _ => {}
        }
    }

    fn visit_ident(&mut self, name: &'ast syn::Ident) {
        if OTHER_WAYS.iter().any(|way| name == way) {
            self.add(&format!("uses {name}: start programs with `Command`"));
        }
    }

    /// The code in a macro is only words here.
    fn visit_macro(&mut self, called: &'ast Macro) {
        let words = called.tokens.to_string();
        if words.contains("Command :: new") {
            self.add("names a program inside a macro, where this check can't follow it");
        }
        visit::visit_macro(self, called);
    }
}

fn renames_command(tree: &UseTree) -> bool {
    match tree {
        UseTree::Path(path) if path.ident == "process" => has_renamed_command(&path.tree),
        UseTree::Path(path) => renames_command(&path.tree),
        UseTree::Group(group) => group.items.iter().any(renames_command),
        _ => false,
    }
}

fn has_renamed_command(tree: &UseTree) -> bool {
    match tree {
        UseTree::Rename(renamed) => renamed.ident == "Command",
        UseTree::Group(group) => group.items.iter().any(has_renamed_command),
        _ => false,
    }
}

fn is_whole_environment(argument: &Expr) -> bool {
    let Expr::Call(call) = argument else {
        return false;
    };
    let Expr::Path(called) = &*call.func else {
        return false;
    };
    let last = called.path.segments.last();
    last.is_some_and(|name| name.ident == "vars" || name.ident == "vars_os")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problems_in(shown: &str, source: &str) -> Vec<String> {
        let mut report = Report::default();
        check(&syn::parse_file(source).unwrap(), shown, &mut report);
        report.problems.into_iter().collect()
    }

    fn problems(source: &str) -> Vec<String> {
        problems_in("uncut-store/src/a.rs", source)
    }

    #[test]
    fn a_program_with_a_cleared_environment_is_fine() {
        for source in [
            r#"fn ps() { Command::new("ps").args(["-p"]).env_clear().output(); }"#,
            r#"fn ps() { let mut c = std::process::Command::new("ps"); c.env_clear().envs(kept(env::vars_os())); c.spawn(); }"#,
            r#"fn a() -> Command { let mut c = Command::new("a"); c.env_clear(); c }"#,
            r#"#[cfg(test)] mod tests { fn ps() { Command::new("ps").output(); } }"#,
            r#"#[test] fn ps() { Command::new("ps").output(); }"#,
            r#"#[cfg(feature = "test-support")] mod support { fn ps() { Command::new("ps").output(); } }"#,
            "fn run(mut command: Command) { command.spawn(); }",
        ] {
            assert_eq!(problems(source), [""; 0], "{source}");
        }
    }

    #[test]
    fn a_program_with_the_environment_of_the_app_is_found() {
        let not_cleared = "starts a program without clearing its environment first";
        for (source, problem) in [
            (
                r#"fn ps() { Command::new("ps").output(); }"#,
                format!("uncut-store/src/a.rs, ps: {not_cleared}"),
            ),
            (
                r#"impl A { fn ps(&self) { let c = tokio::process::Command::new("ps"); self.run(c); } }"#,
                format!("uncut-store/src/a.rs, ps: {not_cleared}"),
            ),
            (
                r#"fn late() { let mut c = Command::new("a"); c.spawn(); c.env_clear(); }"#,
                format!("uncut-store/src/a.rs, late: {not_cleared}"),
            ),
            (
                r#"fn two() { Command::new("a").output(); Command::new("b").env_clear().output(); }"#,
                format!("uncut-store/src/a.rs, two: {not_cleared}"),
            ),
            (
                r#"fn all() { Command::new("a").env_clear().envs(std::env::vars()).output(); }"#,
                "uncut-store/src/a.rs, all: gives a program the whole environment of the app".into(),
            ),
            (
                r#"fn sign_in() { let mut c = Command::new("a"); give(&mut c, &all); c.env_clear(); }"#,
                "uncut-store/src/a.rs, sign_in: gives a program what only the agent's programs may have"
                    .into(),
            ),
            (
                "use std::process::{Command as Program, Stdio};",
                "uncut-store/src/a.rs: calls `Command` by another name, which this check can't follow"
                    .into(),
            ),
            (
                r#"fn select() { choose!(Command::new("a").output()); }"#,
                "uncut-store/src/a.rs, select: names a program inside a macro, where this check can't follow it"
                    .into(),
            ),
            (
                "fn c() { unsafe { libc::fork(); } }",
                "uncut-store/src/a.rs, c: uses fork: start programs with `Command`".into(),
            ),
        ] {
            assert_eq!(problems(source), [problem], "{source}");
        }
    }

    #[test]
    fn only_the_agents_own_starts_may_give_a_sign_in() {
        let source =
            r#"fn start() { let mut c = Command::new("claude"); give(&mut c, &sign_in); }"#;
        assert_eq!(problems_in(AGENT_STARTS[2], source), [""; 0]);
        assert_eq!(problems(source).len(), 2);
    }

    #[test]
    fn a_planted_offender_fails_the_check() {
        let root = tempfile::tempdir().unwrap();
        let write = |file: &str, text: &str| {
            let file = root.path().join("crates").join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        };
        let give = r#"fn start() { let mut c = Command::new("claude"); give(&mut c, &all); }"#;
        for file in AGENT_STARTS {
            write(file, give);
        }
        write(
            "uncut-agent/src/lib.rs",
            "mod claude_skills { mod find; } mod environment { mod shell; } mod team { mod start; }",
        );
        write("uncut-server/src/lib.rs", "mod generate;");
        write("uncut-server/src/generate/mod.rs", "mod claude;");
        write(
            "judge/src/main.rs",
            r#"fn a() { Command::new("a").output(); }"#,
        );
        run(root.path()).unwrap();

        write(
            "uncut-store/src/lib.rs",
            "mod lock;\n#[cfg(test)]\nmod made;",
        );
        write(
            "uncut-store/src/made.rs",
            r#"fn a() { Command::new("a").output(); }"#,
        );
        write(
            "uncut-store/src/lock.rs",
            r#"fn ps() { Command::new("ps").output(); }"#,
        );
        let problem = run(root.path()).unwrap_err().to_string();
        assert!(problem.contains("uncut-store/src/lock.rs, ps: starts a program"));
        assert!(!problem.contains("made.rs"));

        fs::remove_file(root.path().join("crates/uncut-store/src/lib.rs")).unwrap();
        write(AGENT_STARTS[0], "");
        let problem = run(root.path()).unwrap_err().to_string();
        assert!(problem.contains("gives no program the user's sign-in any more"));
    }
}
