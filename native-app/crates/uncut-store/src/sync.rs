use std::fs::File;
use std::io;

/// Whatever a power cut leaves of later writes, it leaves this file whole. Only a `sync_all` that
/// comes after says that the disk has it: on a Mac one of those takes 3 ms and more, so a save has
/// one at its end.
#[cfg(target_os = "macos")]
pub fn sync_before_later_writes(file: &File) -> io::Result<()> {
    use std::os::fd::AsRawFd;

    // SAFETY: F_BARRIERFSYNC takes no argument, and the descriptor is open while `file` is.
    let result = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_BARRIERFSYNC) };
    if result == -1 {
        // Not every file system has it.
        return file.sync_all();
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub fn sync_before_later_writes(file: &File) -> io::Result<()> {
    file.sync_all()
}
