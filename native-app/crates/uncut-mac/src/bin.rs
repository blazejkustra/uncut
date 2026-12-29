use std::path::{Path, PathBuf};

use objc2_foundation::{NSFileManager, NSString, NSURL};

/// Moves a file or a folder to the Bin. Returns where it is there.
pub fn move_to_bin(path: &Path) -> Result<PathBuf, String> {
    let text = path.to_str().ok_or("Its name can't be read.")?;
    let from = NSURL::fileURLWithPath(&NSString::from_str(text));
    let mut now = None;
    let moved = NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&from, Some(&mut now));
    moved.map_err(|error| error.localizedDescription().to_string())?;
    let now = now.and_then(|url| url.path());
    let now = now.ok_or("The Bin doesn't say where it is.")?;
    Ok(PathBuf::from(now.to_string()))
}
