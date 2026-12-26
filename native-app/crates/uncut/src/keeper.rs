//! Where the preferences lie: a file in the app's data folder, or only the memory.

use std::path::PathBuf;

use uncut_ui::preferences::Keeper;

/// Builds of this app keep away from the data of the released one.
const FOLDER: &str = "Library/Application Support/Uncut Native Dev";

/// Where this Mac's list of projects and the preferences are.
pub fn data_folder() -> PathBuf {
    std::env::home_dir().unwrap_or_default().join(FOLDER)
}

pub struct KeptFile(Option<PathBuf>);

impl KeptFile {
    pub fn at(path: PathBuf) -> Self {
        Self(Some(path))
    }

    pub fn nowhere() -> Self {
        Self(None)
    }
}

impl Keeper for KeptFile {
    fn read(&self) -> Option<String> {
        std::fs::read_to_string(self.0.as_ref()?).ok()
    }

    fn write(&self, text: &str) -> Result<(), String> {
        let Some(path) = &self.0 else { return Ok(()) };
        let folder = path.parent().ok_or("The file has no folder.")?;
        std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
        uncut_store::write_atomic(path, text).map_err(|error| error.to_string())
    }
}
