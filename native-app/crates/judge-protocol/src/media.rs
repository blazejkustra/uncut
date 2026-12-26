use std::fs;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use tempfile::TempDir;
use uncut_media::tools::Tools;

#[derive(Deserialize)]
struct Recipe {
    file: String,
    arguments: Vec<String>,
}

/// The files the recorded session imports, laid out as they were there.
pub fn make(recipes: &Path) -> Result<TempDir> {
    let text = fs::read_to_string(recipes).with_context(|| recipes.display().to_string())?;
    let recipes: Vec<Recipe> = serde_json::from_str(&text)?;
    let folder = tempfile::tempdir()?;
    fs::create_dir(folder.path().join("media"))?;
    let tools = Tools::from_environment();
    for Recipe { file, arguments } in recipes {
        let made = Command::new(tools.ffmpeg()?)
            .args(["-v", "error", "-nostdin", "-filter_threads", "2"])
            .args(arguments)
            .arg(folder.path().join("media").join(&file))
            .status()?;
        ensure!(made.success(), "ffmpeg didn't make {file}");
    }
    Ok(folder)
}
