//! The plugins, their pictures and the kit for writing plugins that come inside this program.

use std::borrow::Cow;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use rust_embed::RustEmbed;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::folder::Folder;
use crate::manifest::MANIFEST_FILE;

#[derive(RustEmbed)]
#[folder = "../../../plugins"]
#[include = "*/uncut.module.json"]
#[include = "*/icon.svg"]
#[include = "bundled.json"]
#[include = "catalog/*/*"]
#[exclude = "*.test.ts"]
struct Plugins;

/// The scene scripts of the catalog's components, by plugin folder. They join the files above.
#[derive(RustEmbed)]
#[folder = "scenes"]
struct Scenes;

/// Manifests that tell this app something else than the TypeScript app, in place of those above.
#[derive(RustEmbed)]
#[folder = "native"]
struct Native;

#[derive(RustEmbed)]
#[folder = "../../../packages/plugin-sdk/src"]
#[include = "*.ts"]
struct Kit;

/// What Bun needs to find the kit.
#[derive(RustEmbed)]
#[folder = "kit"]
struct KitForBun;

#[derive(Deserialize)]
struct List {
    bundled: Vec<String>,
}

pub(crate) fn file(path: &str) -> Option<Cow<'static, [u8]>> {
    Native::get(path)
        .or_else(|| Plugins::get(path))
        .or_else(|| Scenes::get(path))
        .map(|file| file.data)
}

/// The plugins that are part of Uncut.
pub fn bundled() -> Vec<Folder> {
    folders(|id, list| list.iter().any(|bundled| bundled == id))
}

/// The plugins that come along, off until the user turns one on.
pub fn catalog() -> Vec<Folder> {
    folders(|id, list| !list.iter().any(|bundled| bundled == id))
}

fn folders(is_wanted: impl Fn(&str, &[String]) -> bool) -> Vec<Folder> {
    let list = file("bundled.json").and_then(|text| serde_json::from_slice::<List>(&text).ok());
    let list = list.map(|list| list.bundled).unwrap_or_default();
    let mut found: Vec<_> = Plugins::iter()
        .filter_map(|path| {
            Some(
                path.strip_suffix(MANIFEST_FILE)?
                    .trim_end_matches('/')
                    .to_string(),
            )
        })
        .filter(|folder| !is_template(folder))
        .filter(|folder| id_of(folder).is_some_and(|id| is_wanted(&id, &list)))
        .collect();
    found.sort_unstable();
    found.into_iter().map(Folder::Shipped).collect()
}

fn is_template(folder: &str) -> bool {
    let name = folder.rsplit('/').next().unwrap_or_default();
    name.starts_with(['_', '.'])
}

fn id_of(folder: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct Named {
        id: String,
    }
    let manifest = file(&format!("{folder}/{MANIFEST_FILE}"))?;
    let named = serde_json::from_slice::<Named>(&manifest).ok()?;
    Some(named.id)
}

/// Writes the files of a shipped plugin into an empty folder.
pub(crate) fn unpack(folder: &str, into: &Path) -> io::Result<()> {
    let below = format!("{folder}/");
    for path in Plugins::iter().chain(Scenes::iter()) {
        if let Some(name) = path.strip_prefix(&below)
            && let Some(bytes) = file(&path)
        {
            write_below(into, name, &bytes)?;
        }
    }
    Ok(())
}

fn write_below(folder: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    let to = folder.join(name);
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(to, bytes)
}

/// The kit that plugins import as `@uncut/plugin-sdk`, unpacked below `folder`. Each version has a
/// folder of its own, so that a plugin that runs keeps its files.
pub(crate) fn kit(folder: &Path) -> io::Result<PathBuf> {
    let kit = Kit::iter().filter_map(|name| Some((Kit::get(&name)?.data, name)));
    let for_bun = KitForBun::iter().filter_map(|name| Some((KitForBun::get(&name)?.data, name)));
    let mut files: Vec<_> = kit
        .chain(for_bun)
        .map(|(bytes, name)| (name, bytes))
        .collect();
    files.sort_unstable();
    let mut hash = Sha256::new();
    for (name, bytes) in &files {
        hash.update(name.as_bytes());
        hash.update(bytes);
    }
    let version: String = hash
        .finalize()
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let kit = folder.join(version);
    for (name, bytes) in &files {
        let is_there = fs::read(kit.join(name.as_ref())).is_ok_and(|there| there == **bytes);
        if !is_there {
            write_below(&kit, name, bytes)?;
        }
    }
    Ok(kit)
}
