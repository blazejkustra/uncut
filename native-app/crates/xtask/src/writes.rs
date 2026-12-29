//! A project may come from someone else with links in it. What the app writes there goes through
//! `uncut_store::in_project`, which refuses a place outside. Every other file that writes is listed
//! here with where it writes.

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::bail;
use syn::visit::{self, Visit};
use syn::{ExprPath, File, Item, ItemUse, Macro, UseTree};

use crate::sources::{each_file_of_the_app, is_only_for_tests};

const WRITERS: &[(&str, &str)] = &[
    ("uncut-server/src/voices/store.rs", "the app's data folder"),
    ("uncut-server/src/voices/worker.rs", "a temporary folder"),
    ("uncut-server/src/plugins/checker.rs", "a temporary folder"),
    (
        "uncut-server/src/telemetry/crashes.rs",
        "the app's data folder",
    ),
    ("uncut-voice/src/tiny.rs", "a temporary folder"),
    ("uncut/src/real/recording.rs", "the app's data folder"),
    (
        "uncut-agent/src/chat/old_file.rs",
        "renames a file at a checked place",
    ),
    (
        "uncut-agent/src/claude_skills/trust.rs",
        "the app's data folder",
    ),
    (
        "uncut-agent/src/claude_skills/write.rs",
        "a temporary folder",
    ),
    (
        "uncut-agent/src/cleanup.rs",
        "moves files between two checked folders",
    ),
    ("uncut-agent/src/session/folder.rs", "a temporary folder"),
    ("uncut/src/real/setup/terminal.rs", "the app's data folder"),
    (
        "uncut-analysis/src/footage/schema.rs",
        "the app's data folder",
    ),
    (
        "uncut-analysis/src/models/download.rs",
        "the app's data folder",
    ),
    ("uncut-analysis/src/transcript/mod.rs", "a temporary folder"),
    (
        "uncut-analysis/src/vision/boxes.rs",
        "a new file in a checked folder",
    ),
    (
        "uncut-analysis/src/vision/matte_file.rs",
        "a new file in a checked folder",
    ),
    (
        "uncut-analysis/src/vision/mod.rs",
        "renames a file in a checked folder",
    ),
    (
        "uncut-engine/src/export/mod.rs",
        "the folder of the export's own files",
    ),
    (
        "uncut-engine/src/export/page.rs",
        "a new file in the folder of the export's own files",
    ),
    (
        "uncut-engine/src/export/place.rs",
        "a chosen place, which the server checked",
    ),
    (
        "uncut-mac/src/vision/matte.rs",
        "renames a file in a checked folder",
    ),
    (
        "uncut-media/src/cache.rs",
        "renames a file in a checked folder",
    ),
    (
        "uncut-media/src/copies/backwards.rs",
        "new files in a checked folder",
    ),
    ("uncut-media/src/filmstrip.rs", "a file in a checked folder"),
    ("uncut-media/src/waveform.rs", "a file in a checked folder"),
    (
        "uncut-plugins/src/generators/services/mod.rs",
        "a new file in a checked folder",
    ),
    (
        "uncut-plugins/src/install/files.rs",
        "the app's data folder",
    ),
    ("uncut-plugins/src/install/mod.rs", "the app's data folder"),
    ("uncut-plugins/src/shipped.rs", "the app's data folder"),
    (
        "uncut-plugins/src/starter.rs",
        "a new folder at a place the user chose",
    ),
    (
        "uncut-server/src/exports/worker.rs",
        "a chosen place, checked before the export",
    ),
    (
        "uncut-server/src/agents/studio/shader.rs",
        "a temporary folder",
    ),
    ("uncut-server/src/generate/animate.rs", "a temporary folder"),
    (
        "uncut-agent/src/claude_skills/files.rs",
        "a temporary folder",
    ),
    (
        "uncut-server/src/brand/shelf.rs",
        "the app's data folder, and checked places of the project",
    ),
    ("uncut-server/src/brand/site.rs", "a temporary folder"),
    ("uncut-server/src/brand/used.rs", "a checked folder"),
    (
        "uncut-server/src/remote/environments.rs",
        "the app's data folder",
    ),
    ("uncut-server/src/remote/mirror.rs", "a temporary folder"),
    (
        "uncut-server/src/remote/transfer.rs",
        "a chosen place outside of any project",
    ),
    ("uncut-server/src/server_log.rs", "the app's data folder"),
    (
        "uncut-server/src/uploads.rs",
        "a new file in a checked folder",
    ),
    (
        "uncut-server/src/templates/film.rs",
        "the app's data folder",
    ),
    ("uncut-server/src/templates/mod.rs", "the app's data folder"),
    (
        "uncut-server/src/templates/scripts.rs",
        "the app's data folder, and checked places of the project",
    ),
    (
        "uncut-server/src/capture/argent/flows.rs",
        "a checked place",
    ),
    (
        "uncut-server/src/capture/argent/recordings.rs",
        "a temporary folder, then a checked folder",
    ),
    (
        "uncut-server/src/footage_search.rs",
        "the app's data folder",
    ),
    ("uncut-server/src/outside/kept.rs", "the app's data folder"),
    ("uncut-server/src/pairing.rs", "the app's data folder"),
    (
        "uncut-server/src/plugins/component.rs",
        "a new file in a checked folder",
    ),
    (
        "uncut-server/src/recent_media/entry.rs",
        "the app's data folder",
    ),
    (
        "uncut-server/src/recent_media/mod.rs",
        "the app's data folder",
    ),
    (
        "uncut-server/src/sounds/folders.rs",
        "the app's data folder",
    ),
    (
        "uncut-server/src/subtitles.rs",
        "a chosen place, checked before",
    ),
    (
        "uncut-server/src/timelines.rs",
        "a chosen place, checked before",
    ),
    (
        "uncut-server/src/whole_files.rs",
        "new files in a checked folder",
    ),
    (
        "uncut-store/src/atomic.rs",
        "what `write_in_project` writes with",
    ),
    ("uncut-store/src/copy.rs", "a new folder"),
    (
        "uncut-store/src/file_lock.rs",
        "the app's data folder, and a checked lock of a project",
    ),
    ("uncut-store/src/history/schema.rs", "a checked place"),
    ("uncut-store/src/in_project.rs", "the check itself"),
    ("uncut-store/src/pending.rs", "a checked place"),
    ("uncut-store/src/projects.rs", "a new folder"),
    ("uncut-store/src/recents.rs", "the app's data folder"),
    ("uncut-store/src/settings.rs", "the app's data folder"),
    (
        "uncut-ui/src/shell/welcome.rs",
        "brings a whole project back from the Bin",
    ),
    ("uncut/src/host.rs", "moves a whole project, for tests"),
    ("uncut/src/keeper.rs", "the app's data folder"),
];
const OF_FS: [&str; 7] = [
    "copy",
    "create_dir",
    "create_dir_all",
    "hard_link",
    "rename",
    "symlink",
    "write",
];
const OF_TYPES: [(&str, &str); 7] = [
    ("Connection", "open"),
    ("Connection", "open_with_flags"),
    ("DirBuilder", "new"),
    ("File", "create"),
    ("File", "create_new"),
    ("File", "options"),
    ("OpenOptions", "new"),
];

pub fn run(root: &Path) -> anyhow::Result<()> {
    let mut found = Found::default();
    each_file_of_the_app(root, &mut |shown, file| found.read(shown, file))?;
    if found.problems.is_empty() {
        println!("check-writes: ok, {} files write", found.writers);
        return Ok(());
    }
    let problems: Vec<_> = found.problems.into_iter().collect();
    bail!(
        "These writes could follow a link out of a project. Use `write_in_project`, \
         `folder_in_project`, `new_file_in_project` or `place_in_project` of uncut-store, or list the file in \
         xtask/src/writes.rs when it never writes into a project:\n{}",
        problems.join("\n")
    )
}

#[derive(Default)]
struct Found {
    problems: BTreeSet<String>,
    writers: usize,
}

impl Found {
    fn read(&mut self, shown: &str, file: &File) {
        let mut reader = Reader {
            function: String::new(),
            writes: BTreeSet::new(),
        };
        reader.visit_file(file);
        if WRITERS.iter().any(|(writer, _)| *writer == shown) {
            self.writers += 1;
            return;
        }
        let writes = reader.writes.into_iter();
        let problems = writes.map(|write| format!("{shown}{write}"));
        self.problems.extend(problems);
    }
}

struct Reader {
    function: String,
    writes: BTreeSet<String>,
}

impl Reader {
    fn add(&mut self, write: &str) {
        let place = match self.function.as_str() {
            "" => String::new(),
            function => format!(", {function}"),
        };
        self.writes.insert(format!("{place}: {write}"));
    }

    fn in_function(&mut self, name: &syn::Ident, read: impl FnOnce(&mut Self)) {
        let outer = std::mem::replace(&mut self.function, name.to_string());
        read(self);
        self.function = outer;
    }
}

impl<'ast> Visit<'ast> for Reader {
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
        for name in taken_out_of_fs(&item.tree, false) {
            self.add(&format!(
                "takes {name} out of `fs`, where this check can't follow it"
            ));
        }
    }

    fn visit_expr_path(&mut self, path: &'ast ExprPath) {
        let names = path.path.segments.iter().map(|part| part.ident.to_string());
        let names: Vec<_> = names.collect();
        let names: Vec<_> = names.iter().map(String::as_str).collect();
        match names.as_slice() {
            [.., "write_atomic"] => self.add("write_atomic"),
            [.., "fs", name] if OF_FS.contains(name) => self.add(&format!("fs::{name}")),
            [.., of, name] if OF_TYPES.contains(&(*of, *name)) => {
                self.add(&format!("{of}::{name}"));
            }
            _ => {}
        }
        visit::visit_expr_path(self, path);
    }

    /// The code in a macro is only words here.
    fn visit_macro(&mut self, called: &'ast Macro) {
        let words = called.tokens.to_string();
        let of_fs = OF_FS.map(|name| format!("fs :: {name} ("));
        let of_types = OF_TYPES.map(|(of, name)| format!("{of} :: {name} ("));
        let mut writes = of_fs.iter().chain(&of_types);
        if words.contains("write_atomic") || writes.any(|write| words.contains(write)) {
            self.add("writes inside a macro, where this check can't follow it");
        }
    }
}

fn taken_out_of_fs(tree: &UseTree, is_in_fs: bool) -> Vec<String> {
    let known = |name: &syn::Ident| {
        let name = name.to_string();
        let is_write = is_in_fs && OF_FS.contains(&name.as_str());
        is_write.then_some(name)
    };
    match tree {
        UseTree::Path(path) => {
            let is_fs = path.ident == "fs" || (is_in_fs && path.ident == "unix");
            taken_out_of_fs(&path.tree, is_fs)
        }
        UseTree::Group(group) => {
            let trees = group.items.iter();
            trees
                .flat_map(|tree| taken_out_of_fs(tree, is_in_fs))
                .collect()
        }
        UseTree::Name(name) => known(&name.ident).into_iter().collect(),
        UseTree::Rename(renamed) => {
            let types = OF_TYPES.map(|(of, _)| of);
            let is_type = types.iter().any(|of| renamed.ident == of);
            let renamed_type = is_type.then(|| renamed.ident.to_string());
            known(&renamed.ident).or(renamed_type).into_iter().collect()
        }
        UseTree::Glob(_) if is_in_fs => vec!["everything".to_string()],
        UseTree::Glob(_) => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn problems_in(shown: &str, source: &str) -> Vec<String> {
        let mut found = Found::default();
        found.read(shown, &syn::parse_file(source).unwrap());
        found.problems.into_iter().collect()
    }

    fn problems(source: &str) -> Vec<String> {
        problems_in("uncut-server/src/a.rs", source)
    }

    #[test]
    fn reading_and_checked_writes_are_fine() {
        for source in [
            r#"fn a(p: &Path) { fs::read(p); File::open(p); fs::remove_file(p); }"#,
            r#"fn a(p: &Path) { write_in_project(p, "a.json", "{}"); folder_in_project(p, "media"); }"#,
            r#"#[cfg(test)] mod tests { fn a() { fs::write("a", ""); } }"#,
            r#"#[test] fn a() { fs::write("a", ""); }"#,
            "use std::fs::{self, File, OpenOptions};",
            "use std::os::unix::fs::OpenOptionsExt;",
        ] {
            assert_eq!(problems(source), [""; 0], "{source}");
        }
    }

    #[test]
    fn a_raw_write_is_found() {
        for (source, problem) in [
            (r#"fn a() { fs::write("a", ""); }"#, ", a: fs::write"),
            (r#"fn a() { std::fs::copy(b, c); }"#, ", a: fs::copy"),
            (
                "async fn a() { tokio::fs::create_dir_all(b).await; }",
                ", a: fs::create_dir_all",
            ),
            (
                "impl A { fn a(&self) { OpenOptions::new().write(true).open(b); } }",
                ", a: OpenOptions::new",
            ),
            ("fn a() { File::create(b); }", ", a: File::create"),
            (
                "fn a() { rusqlite::Connection::open(b); }",
                ", a: Connection::open",
            ),
            ("fn a() { write_atomic(b, c); }", ", a: write_atomic"),
            (
                "fn a() { names.map(fs::create_dir); }",
                ", a: fs::create_dir",
            ),
            (
                "use std::os::unix::fs::symlink;",
                ": takes symlink out of `fs`, where this check can't follow it",
            ),
            (
                "use std::{fs::{rename as moved}, io};",
                ": takes rename out of `fs`, where this check can't follow it",
            ),
            (
                "use std::fs::File as Paper;",
                ": takes File out of `fs`, where this check can't follow it",
            ),
            (
                r#"fn a() { warn!("{:?}", fs::write("a", "")); }"#,
                ", a: writes inside a macro, where this check can't follow it",
            ),
        ] {
            let expected = format!("uncut-server/src/a.rs{problem}");
            assert_eq!(problems(source), [expected], "{source}");
        }
    }

    #[test]
    fn a_planted_write_fails_the_check() {
        let root = tempfile::tempdir().unwrap();
        let write = |file: &str, text: &str| {
            let file = root.path().join("crates").join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        };
        let a_write = r#"fn a() { fs::write("a", ""); }"#;
        write("uncut-server/src/lib.rs", "mod brief; mod whole_files;");
        write("uncut-server/src/brief.rs", a_write);
        write("uncut-server/src/whole_files.rs", a_write);
        write("judge/src/main.rs", a_write);
        let problem = run(root.path()).unwrap_err().to_string();
        assert!(problem.contains("uncut-server/src/brief.rs, a: fs::write"));
        assert!(!problem.contains("whole_files.rs"));
        assert!(!problem.contains("judge"));
    }
}
