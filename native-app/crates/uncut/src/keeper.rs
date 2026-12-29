//! Where the preferences lie: a file in the app's data folder, or only the memory.

use std::path::PathBuf;

use uncut_core::release::Channel;
use uncut_media::trouble;
use uncut_ui::preferences::Keeper;

/// Where this Mac's list of projects and the preferences are.
pub fn data_folder() -> PathBuf {
    let home = std::env::home_dir().unwrap_or_default();
    home.join("Library/Application Support")
        .join(Channel::own().data_folder())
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
        std::fs::create_dir_all(folder).map_err(|error| trouble::sentence(&error))?;
        uncut_store::write_atomic(path, text).map_err(|error| trouble::sentence(&error))
    }
}
