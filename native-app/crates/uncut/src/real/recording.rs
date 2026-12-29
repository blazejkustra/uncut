//! What a window records with, and where its takes go.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use uncut_media::capture::Recorder;
use uncut_media::trouble;
use uncut_protocol::{CAPTURE_FOLDER, SaveMulti};
use uncut_ui::host::{Studio, TakeFolders};

/// Takes go into the project, and recordings for a voice into the app's folder.
struct Folders {
    data: PathBuf,
}

const VOICE_FOLDER: &str = "voice-takes";

impl TakeFolders for Folders {
    fn make(&self, project: &Path, take: Option<&str>) -> Result<PathBuf, String> {
        let folder = match take {
            Some(take) => Path::new(CAPTURE_FOLDER).join(take),
            None => PathBuf::from(CAPTURE_FOLDER),
        };
        uncut_store::folder_in_project(project, folder).map_err(|error| {
            format!(
                "The project's folder can't be written to: {}.",
                trouble::reason(&error)
            )
        })
    }

    fn voice(&self) -> Result<PathBuf, String> {
        let folder = self.data.join(VOICE_FOLDER);
        let kept = match fs::remove_dir_all(&folder) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => fs::create_dir_all(&folder),
        };
        kept.map_err(|error| {
            format!("The recording can't be saved: {}.", trouble::reason(&error))
        })?;
        let moment = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        let number = moment.unwrap_or_default().as_millis();
        Ok(folder.join(format!("take-{number}.m4a")))
    }

    fn note(&self, project: &Path, take: &SaveMulti) {
        if let Err(error) = uncut_server::note_take(project, take) {
            tracing::warn!("a take that begins couldn't be noted: {error}");
        }
    }

    fn remove(&self, take: &Path) {
        let is_ours = take
            .ancestors()
            .skip(1)
            .any(|folder| folder.ends_with(CAPTURE_FOLDER));
        if !is_ours {
            return;
        }
        let removed = match take.is_dir() {
            true => fs::remove_dir_all(take),
            false => fs::remove_file(take),
        };
        if let Err(error) = removed
            && error.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!("a take that wasn't kept is still there: {error}");
        }
    }
}

/// Tests draw a Mac of their own: `UNCUT_DRAWN_CAPTURE` is allowed, unasked or refused.
#[cfg(feature = "driver")]
pub fn drawn() -> Option<Arc<dyn Recorder>> {
    use uncut_mac::capture::{DrawnAccess, DrawnMac, drawn_recorder};
    use uncut_media::capture::Part;
    let access = match std::env::var("UNCUT_DRAWN_CAPTURE").ok()?.as_str() {
        "unasked" => DrawnAccess::NotAsked,
        "refused" => DrawnAccess::Refused,
        _ => DrawnAccess::Allowed,
    };
    let silent = std::env::var("UNCUT_DRAWN_SILENT").unwrap_or_default();
    let is_silent = |part: &Part| silent.contains(&format!("{part:?}"));
    let silent = Part::ALL.into_iter().filter(is_silent).collect();
    let file = |name| std::env::var_os(name).map(PathBuf::from);
    Some(drawn_recorder(DrawnMac {
        access,
        closed: file("UNCUT_DRAWN_CLOSED"),
        unplugged: file("UNCUT_DRAWN_UNPLUGGED"),
        silent,
    }))
}

#[cfg(not(feature = "driver"))]
fn drawn() -> Option<Arc<dyn Recorder>> {
    None
}

pub fn studio(data: &Path) -> Studio {
    Studio {
        recorder: drawn().unwrap_or_else(uncut_mac::capture::recorder),
        folders: Arc::new(Folders { data: data.into() }),
    }
}
