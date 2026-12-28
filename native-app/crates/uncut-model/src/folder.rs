use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::{fmt, fs, io};

/// A folder on the disk, whichever path leads to it. It stays the same when the folder is renamed,
/// and a copy has another one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FolderId {
    device: u64,
    inode: u64,
}

impl FolderId {
    pub fn of(folder: &Path) -> io::Result<Self> {
        let found = fs::metadata(folder)?;
        Ok(Self {
            device: found.dev(),
            inode: found.ino(),
        })
    }

    /// As it is written out.
    pub fn parse(text: &str) -> Option<Self> {
        let (device, inode) = text.split_once(':')?;
        Some(Self {
            device: device.parse().ok()?,
            inode: inode.parse().ok()?,
        })
    }

    /// Whether they are two folders of one disk. A disk that comes back can have another number.
    pub fn is_beside(self, other: Self) -> bool {
        self.device == other.device && self.inode != other.inode
    }
}

impl fmt::Display for FolderId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}:{}", self.device, self.inode)
    }
}

pub fn is_same_folder(one: &Path, other: &Path) -> bool {
    let is_same = || Some(FolderId::of(one).ok()? == FolderId::of(other).ok()?);
    one == other || is_same().unwrap_or(false)
}
