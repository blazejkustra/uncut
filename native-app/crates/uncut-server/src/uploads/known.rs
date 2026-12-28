//! Finds the file that is about to be sent among those the project has, so that it needn't be.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sha2::{Digest, Sha256};
use uncut_model::Project;

use super::safe_name;
use crate::paths::name_of;

/// Of a larger file only the start, the middle and the end are read.
const PIECE: u64 = 1024 * 1024;
const PIECES: u64 = 3;

/// What a file on another computer is told apart by.
pub(crate) struct Looks {
    pub name: String,
    pub size: u64,
    pub digest: String,
}

pub(crate) fn digest_of(file: &mut File, size: u64) -> io::Result<String> {
    let apart = PIECE.max(size.saturating_sub(PIECE) / (PIECES - 1));
    let mut hash = Sha256::new();
    for number in 0..PIECES {
        let mut piece = Vec::new();
        file.seek(SeekFrom::Start(apart * number))?;
        file.take(PIECE).read_to_end(&mut piece)?;
        hash.update(&piece);
    }
    let hash = hash.finalize();
    Ok(hash.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// The file of a media with the name, the size and the content of that one.
pub(super) fn among(project: &Arc<Project>, folder: &Path, wanted: &Looks) -> Option<PathBuf> {
    let name = safe_name(&wanted.name);
    let files = project.media.iter().filter_map(|media| {
        let path = folder.join(&media.path);
        (media.name == wanted.name || name_of(&path) == name).then_some(path)
    });
    let is_same = |path: &PathBuf| {
        let mut file = File::open(path)?;
        let size = file.metadata()?.len();
        io::Result::Ok(size == wanted.size && digest_of(&mut file, size)? == wanted.digest)
    };
    files
        .into_iter()
        .find(|path| is_same(path).unwrap_or(false))
}
