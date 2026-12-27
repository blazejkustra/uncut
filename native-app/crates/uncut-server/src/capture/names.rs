use std::path::{Path, PathBuf};

/// "20261227-131500", now.
pub(crate) fn stamp() -> String {
    jiff::ZonedDateTime::now()
        .strftime("%Y%m%d-%H%M%S")
        .to_string()
}

/// "Take.mp4", or "Take 2.mp4" when that is there.
pub(crate) fn free_file(folder: &Path, name: &str, extension: &str) -> PathBuf {
    let numbered = (2_u32..).map(|number| format!("{name} {number}.{extension}"));
    let mut files = std::iter::once(format!("{name}.{extension}")).chain(numbered);
    let free = files.find_map(|file| {
        let file = folder.join(file);
        (!file.exists()).then_some(file)
    });
    free.unwrap_or_else(|| folder.join(name))
}
