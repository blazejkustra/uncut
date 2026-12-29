//! The source of every crate that is part of the app, without what only tests have.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Context;
use syn::{Attribute, File, Item};

const NOT_IN_THE_APP: [&str; 2] = ["judge", "xtask"];

/// Gives each file with its path below `crates`.
pub fn each_file_of_the_app(root: &Path, read: &mut dyn FnMut(&str, &File)) -> anyhow::Result<()> {
    let crates = root.join("crates");
    for folder in folders_of_the_app(&crates)? {
        let lib = ["src/lib.rs", "src/main.rs"].map(|file| folder.join(file));
        for start in lib.iter().filter(|file| file.is_file()) {
            read_module(start, &folder.join("src"), &crates, read)?;
        }
    }
    Ok(())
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
    read: &mut dyn FnMut(&str, &File),
) -> anyhow::Result<()> {
    let shown = file.strip_prefix(crates).unwrap_or(file);
    let shown = shown.to_string_lossy().into_owned();
    let source = fs::read_to_string(file).with_context(|| format!("reading {shown}"))?;
    let parsed = syn::parse_file(&source).with_context(|| format!("parsing {shown}"))?;
    read(&shown, &parsed);
    for module in modules_in(&parsed.items, Path::new("")) {
        let places = [
            below.join(&module).with_extension("rs"),
            below.join(&module).join("mod.rs"),
        ];
        let next = places.iter().find(|place| place.is_file());
        let next = next.with_context(|| format!("{shown}: no file for {}", module.display()))?;
        read_module(next, &below.join(&module), crates, read)?;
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

pub fn is_only_for_tests(attributes: &[Attribute]) -> bool {
    attributes.iter().any(|attribute| {
        let Ok(list) = attribute.meta.require_list() else {
            return attribute.path().is_ident("test");
        };
        let condition = list.tokens.to_string();
        list.path.is_ident("cfg")
            && matches!(condition.as_str(), "test" | "feature = \"test-support\"")
    })
}
