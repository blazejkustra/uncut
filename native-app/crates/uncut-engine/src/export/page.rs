use std::fs::File;
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use uncut_media::{Cancel, MediaError};

use crate::EngineError;

/// Of the video, a multiple of 3 so that every piece decodes on its own. Browsers don't take a
/// whole video as one text.
const PIECE: usize = 3 << 18;

/// A page that carries its video: the video stands between the two texts, in pieces.
#[derive(Clone, Debug)]
pub struct Page {
    pub before: String,
    pub after: String,
    /// What stands around each piece, which is base64.
    pub around: (String, String),
}

pub(super) fn into_page(
    page: &Page,
    video: &Path,
    to: PathBuf,
    cancel: &Cancel,
) -> Result<PathBuf, EngineError> {
    match write(page, video, &to, cancel) {
        Ok(true) => Ok(to),
        Ok(false) => Err(EngineError::Cancelled),
        Err(error) => Err(EngineError::Media {
            media: None,
            error: MediaError::from(error),
        }),
    }
}

/// False when it was cancelled on the way.
fn write(page: &Page, video: &Path, to: &Path, cancel: &Cancel) -> io::Result<bool> {
    let video = File::open(video)?;
    let mut file = BufWriter::new(File::create_new(to)?);
    let (start, end) = &page.around;
    file.write_all(page.before.as_bytes())?;
    let mut piece = Vec::with_capacity(PIECE);
    loop {
        piece.clear();
        let read = (&video).take(PIECE as u64).read_to_end(&mut piece)?;
        if read == 0 {
            break;
        }
        if cancel.is_cancelled() {
            return Ok(false);
        }
        write!(file, "{start}{}{end}", STANDARD.encode(&piece))?;
    }
    file.write_all(page.after.as_bytes())?;
    file.flush()?;
    Ok(true)
}
