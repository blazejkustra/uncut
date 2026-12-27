//! Whether outside agents are let in, and the token they bring.

use std::path::{Path, PathBuf};
use std::{fs, io};

use serde_json::{Value, json};
use uncut_store::write_atomic;

use crate::pairing::{load_or_make_token, renew_token};

const TOKEN_FILE: &str = "external-mcp-token";
const SETTINGS_FILE: &str = "external-mcp.json";

/// In Uncut's data folder.
#[derive(Clone, Debug)]
pub struct OutsideDoor {
    folder: PathBuf,
}

impl OutsideDoor {
    pub fn in_folder(data_folder: &Path) -> Self {
        Self {
            folder: data_folder.to_path_buf(),
        }
    }

    pub fn is_open(&self) -> bool {
        let text = fs::read(self.folder.join(SETTINGS_FILE)).unwrap_or_default();
        let kept: Value = serde_json::from_slice(&text).unwrap_or_default();
        kept["enabled"] == true
    }

    pub fn set_open(&self, is_open: bool) -> io::Result<()> {
        fs::create_dir_all(&self.folder)?;
        let text = json!({ "enabled": is_open }).to_string();
        write_atomic(&self.folder.join(SETTINGS_FILE), &format!("{text}\n"))
    }

    /// Made the first time.
    pub fn token(&self) -> io::Result<String> {
        load_or_make_token(&self.folder.join(TOKEN_FILE))
    }

    /// The one before opens nothing any more.
    pub fn new_token(&self) -> io::Result<String> {
        renew_token(&self.folder.join(TOKEN_FILE))
    }
}
