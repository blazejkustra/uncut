//! The logos and fonts of the kit a project uses, copied into its `brand/used`. The preview, the
//! export and every other program that draws the project read them there.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::{fs, time::SystemTime};

use uncut_protocol::{BrandFont, BrandKit};
use uncut_scene::is_family;
use uncut_store::{folder_in_project, place_in_project};

use super::shape::{ending_of, is_font};
use crate::whole_files::copy_new;

const FOLDER: &str = "brand/used";
const LOGOS: [&str; 3] = ["logo-light", "logo-dark", "logo-mark"];

type Files = BTreeMap<String, String>;

/// The name in the project of each file, by where it is.
fn wanted(kit: &BrandKit, files: &Files) -> Vec<(String, PathBuf)> {
    let logos = [&kit.logos.light, &kit.logos.dark, &kit.logos.mark];
    let logos = LOGOS.iter().zip(logos).filter_map(|(slot, name)| {
        let name = name.as_ref()?;
        let path = files.get(name)?;
        Some((format!("{slot}.{}", ending_of(name)), path.into()))
    });
    let fonts = kit.fonts.iter().enumerate().filter_map(|(place, font)| {
        let name = font.file.as_ref().filter(|name| is_font(name))?;
        Some((name_of(font, place, name), files.get(name)?.into()))
    });
    logos.chain(fonts).collect()
}

/// Texts ask for a font by the family that the kit gives it, which they find in the file's name.
fn name_of(font: &BrandFont, place: usize, file: &str) -> String {
    if !is_family(&font.family) || font.family.contains(['-', '_']) {
        return file.to_owned();
    }
    format!("{}-{place}.{}", font.family, ending_of(file))
}

fn look(file: &Path) -> io::Result<(u64, SystemTime)> {
    let about = fs::metadata(file)?;
    Ok((about.len(), about.modified()?))
}

fn is_newer(from: &Path, to: &Path) -> bool {
    match (look(from), look(to)) {
        (Ok((length, changed)), Ok((kept, copied))) => length != kept || changed > copied,
        (from, _) => from.is_ok(),
    }
}

pub fn keep(project: &Path, kit: &BrandKit, files: Option<&Files>) -> io::Result<()> {
    let wanted = files.map(|files| wanted(kit, files)).unwrap_or_default();
    if wanted.is_empty() {
        return forget(project);
    }
    let folder = folder_in_project(project, FOLDER)?;
    for entry in fs::read_dir(&folder)?.flatten() {
        let is_wanted = wanted.iter().any(|(name, _)| entry.file_name() == **name);
        if !is_wanted && entry.file_type()?.is_file() {
            fs::remove_file(entry.path())?;
        }
    }
    for (name, from) in wanted {
        let to = folder.join(&name);
        if is_newer(&from, &to) {
            if to.symlink_metadata().is_ok() {
                fs::remove_file(&to)?;
            }
            copy_new(&from, &folder, &name)?;
        }
    }
    Ok(())
}

pub fn forget(project: &Path) -> io::Result<()> {
    if project.join(FOLDER).symlink_metadata().is_err() {
        return Ok(());
    }
    fs::remove_dir_all(place_in_project(project, FOLDER)?)
}

fn files_in(project: &Path) -> Vec<PathBuf> {
    let folder = project.join(FOLDER);
    let is_own = folder.symlink_metadata().is_ok_and(|about| about.is_dir());
    let entries = is_own.then(|| fs::read_dir(folder).ok()).flatten();
    let entries = entries.into_iter().flatten().flatten();
    let files = entries.filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()));
    let mut files: Vec<_> = files.map(|entry| entry.path()).collect();
    files.sort();
    files
}

pub(crate) fn fonts(project: &Path) -> Vec<PathBuf> {
    let files = files_in(project).into_iter();
    files
        .filter(|file| is_font(&file.to_string_lossy()))
        .collect()
}

/// The file behind `brand:logo` and its kind. A kit with one logo has it for every slot.
pub(crate) fn logo(project: &Path, marker: &str) -> Option<PathBuf> {
    let files = files_in(project);
    let of = |slot: &str| {
        let is_it = |file: &&PathBuf| file.file_stem().is_some_and(|stem| stem == slot);
        files.iter().find(is_it).cloned()
    };
    let [light, dark, mark] = LOGOS;
    let order = match marker {
        "logo-light" => [light, mark, dark],
        "logo-mark" => [mark, dark, light],
        _ => [dark, light, mark],
    };
    order.into_iter().find_map(of)
}
