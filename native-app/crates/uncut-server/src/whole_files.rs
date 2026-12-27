//! Files that get their name only when they are whole, and never take the place of another.

use std::fs::{self, File};
use std::io::{self, ErrorKind, Read};
use std::path::Path;

use tempfile::TempPath;
use uuid::Uuid;

const PIECE: usize = 64 * 1024;

/// Gives a whole file another name in the same folder. False when something has it already.
pub(crate) fn link_new(whole: &Path, target: &Path) -> io::Result<bool> {
    match fs::hard_link(whole, target) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => Ok(false),
        // Some disks have no links.
        Err(_) => write_new(whole, target),
    }
}

fn write_new(whole: &Path, target: &Path) -> io::Result<bool> {
    let mut from = File::open(whole)?;
    let mut to = match File::create_new(target) {
        Ok(to) => to,
        Err(error) if error.kind() == ErrorKind::AlreadyExists => return Ok(false),
        Err(error) => return Err(error),
    };
    if let Err(error) = io::copy(&mut from, &mut to) {
        let _ = fs::remove_file(target);
        return Err(error);
    }
    Ok(true)
}

pub(crate) fn have_same_bytes(one: &Path, other: &Path) -> io::Result<bool> {
    let (mut one, mut other) = (File::open(one)?, File::open(other)?);
    if one.metadata()?.len() != other.metadata()?.len() {
        return Ok(false);
    }
    let (mut piece, mut same) = (vec![0; PIECE], vec![0; PIECE]);
    loop {
        let count = one.read(&mut piece)?;
        if count == 0 {
            return Ok(true);
        }
        other.read_exact(&mut same[..count])?;
        if piece[..count] != same[..count] {
            return Ok(false);
        }
    }
}

/// Copies a file into a folder, where it is hidden until it gets its name. False when something
/// has that name already.
pub(crate) fn copy_new(from: &Path, folder: &Path, name: &str) -> io::Result<bool> {
    let part = hidden_copy(from, folder)?;
    link_new(&part, &folder.join(name))
}

/// Gone when it is dropped.
pub(crate) fn hidden_copy(from: &Path, folder: &Path) -> io::Result<TempPath> {
    let path = folder.join(format!(".{}.part", Uuid::new_v4()));
    let part = TempPath::try_from_path(path)?;
    fs::copy(from, &part)?;
    Ok(part)
}
