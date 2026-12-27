//! The licences of what is in the app: the parts named in the repository's own list, the fonts, and
//! every crate with the texts that it comes with.

use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use anyhow::Context;
use cargo_metadata::{DependencyKind, Metadata, Package, PackageId};

use super::Plan;
use crate::cargo;

const LINE: &str = "==============================================================================";
/// Parts of the list that only the old app has.
const OF_THE_OLD_APP: [&str; 5] = [
    "Electron",
    "npm",
    "Licence texts",
    "Rust crates",
    "Graphic libraries",
];
/// Where the list says that something lies, and where this app has it.
const PLACES: [(&str, &str); 2] = [
    (", licence in Resources/fonts/OFL.txt)", ")"),
    (
        "Shipped in Resources/sfx",
        "Shipped inside the app's program",
    ),
];
const TEXTS: [&str; 6] = [
    "LICENSE",
    "LICENCE",
    "COPYING",
    "NOTICE",
    "COPYRIGHT",
    "UNLICENSE",
];

pub fn write(plan: &Plan) -> anyhow::Result<String> {
    let mut notices = of_the_repository(plan)?;
    for file in sorted(&plan.root.join("assets/fonts"))? {
        if let Some(font) = file.strip_suffix("-OFL.txt") {
            let text = fs::read_to_string(plan.root.join("assets/fonts").join(&file))?;
            add(&mut notices, &format!("Font: {font}"), &text);
        }
    }
    for (name, file) in [
        (
            "Verbalis (reads numbers and dates out)",
            "crates/uncut-voice/assets/verbalis/LICENSE.txt",
        ),
        (
            "Unicode data in Verbalis",
            "crates/uncut-voice/assets/verbalis/LICENSE-UNICODE.txt",
        ),
        (
            "Lucide icons",
            "crates/uncut-ui/assets/icons/LICENSE-LUCIDE.txt",
        ),
        (
            "Sparkle (installs updates)",
            "packaging/sparkle.LICENSE.txt",
        ),
    ] {
        let text = fs::read_to_string(plan.root.join(file)).with_context(|| file.to_string())?;
        add(&mut notices, name, &text);
    }
    add(&mut notices, "Rust crates", &crates()?);
    Ok(notices)
}

fn add(notices: &mut String, name: &str, text: &str) {
    let _ = write!(notices, "{LINE}\n{name}\n{LINE}\n\n{}\n\n", text.trim());
}

fn of_the_repository(plan: &Plan) -> anyhow::Result<String> {
    let file = plan.root.parent().unwrap_or(&plan.root);
    let all = fs::read_to_string(file.join("THIRD_PARTY_NOTICES"))?;
    let mut notices = String::from(
        "Uncut: third-party notices\n\nUncut itself is MIT licensed (see LICENSE.txt).\n\n",
    );
    let line = format!("{LINE}\n");
    let mut parts = all.split(&line).skip(1);
    while let (Some(name), Some(text)) = (parts.next(), parts.next()) {
        let name = name.trim();
        if !OF_THE_OLD_APP.iter().any(|old| name.starts_with(old)) {
            let moved = PLACES
                .iter()
                .fold(text.to_string(), |text, (from, to)| text.replace(from, to));
            add(&mut notices, name, &moved);
        }
    }
    Ok(notices)
}

fn crates() -> anyhow::Result<String> {
    let metadata = cargo::metadata(&cargo::workspace_manifest(), cargo::MAC_TARGET)?;
    let mut list = String::new();
    let mut texts: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for package in shipped(&metadata)? {
        let name = format!("{} {}", package.name, package.version);
        let licence = package.license.as_deref().unwrap_or("see its text");
        let _ = writeln!(list, "{name}: {licence}");
        let folder = package.manifest_path.parent().context("no folder")?;
        for file in sorted(folder.as_std_path())? {
            let upper = file.to_uppercase();
            if !TEXTS.iter().any(|text| upper.starts_with(text)) {
                continue;
            }
            if let Ok(text) = fs::read_to_string(folder.as_std_path().join(&file)) {
                texts
                    .entry(text.trim().to_string())
                    .or_default()
                    .push(name.clone());
            }
        }
    }
    for (text, names) in texts {
        let _ = write!(
            list,
            "\n{}\n{}\n\n{text}\n",
            "-".repeat(78),
            names.join(", ")
        );
    }
    Ok(list)
}

/// What the app's program is linked with, without our own crates.
fn shipped(metadata: &Metadata) -> anyhow::Result<Vec<&Package>> {
    let resolve = metadata.resolve.as_ref().context("no dependency graph")?;
    let is_app = |package: &&Package| package.name == "uncut" && package.source.is_none();
    let app = metadata.packages.iter().find(is_app).context("no app")?;
    let mut waiting: Vec<&PackageId> = vec![&app.id];
    let mut seen: HashSet<&PackageId> = waiting.iter().copied().collect();
    while let Some(id) = waiting.pop() {
        let Some(node) = resolve.nodes.iter().find(|node| node.id == *id) else {
            continue;
        };
        for dependency in &node.deps {
            let is_linked =
                |kind: &cargo_metadata::DepKindInfo| kind.kind == DependencyKind::Normal;
            if dependency.dep_kinds.iter().any(is_linked) && seen.insert(&dependency.pkg) {
                waiting.push(&dependency.pkg);
            }
        }
    }
    let mut packages: Vec<&Package> = seen.into_iter().map(|id| &metadata[id]).collect();
    packages.retain(|package| package.source.is_some());
    packages.sort_by_key(|package| (package.name.to_string(), package.version.clone()));
    Ok(packages)
}

fn sorted(folder: &Path) -> anyhow::Result<Vec<String>> {
    let names =
        fs::read_dir(folder)?.map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()));
    let mut names: Vec<String> = names.collect::<anyhow::Result<_>>()?;
    names.sort();
    Ok(names)
}
