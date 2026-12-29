use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::sync::sync_before_later_writes;

static WRITES: AtomicU64 = AtomicU64::new(0);

/// Replaces a file whole: readers see the old text or the new one, and once this returns a crash
/// or a power cut keeps the new one. A symlink stays, and what it points at is replaced.
pub fn write_atomic(path: &Path, text: &str) -> io::Result<()> {
    let target = link_target(path)?;
    let folder = target.parent().ok_or(ErrorKind::InvalidInput)?;
    let temporary = folder.join(temporary_name(target.file_name().unwrap_or_default()));
    let written = write_synced(&temporary, text).and_then(|()| fs::rename(&temporary, &target));
    if let Err(error) = written {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    File::open(folder)?.sync_all()
}

fn link_target(path: &Path) -> io::Result<PathBuf> {
    match fs::canonicalize(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(path.to_path_buf()),
        found => found,
    }
}

fn temporary_name(name: &OsStr) -> OsString {
    let write = WRITES.fetch_add(1, Ordering::Relaxed) + 1;
    let mut temporary = OsString::from(".");
    temporary.push(name);
    temporary.push(format!(".tmp-{}-{write}", std::process::id()));
    temporary
}

fn write_synced(path: &Path, text: &str) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(text.as_bytes())?;
    sync_before_later_writes(&file)
}
