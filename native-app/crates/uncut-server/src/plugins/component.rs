use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::Path;

const FOLDER: &str = "graphics";
const MOST_COPIES: u32 = 100;

/// The path of the script in the project. A script that is there already is used again, another one
/// under its name is never written over.
pub(super) fn copy(project: &Path, id: &str, scene: &str) -> Result<String, String> {
    let folder = project.join(FOLDER);
    fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let real = |path: &Path| path.canonicalize().map_err(|error| error.to_string());
    let (folder, project) = (real(&folder)?, real(project)?);
    if folder == project || !folder.starts_with(&project) {
        return Err("the project's graphics folder points outside the project".into());
    }
    for number in 1..=MOST_COPIES {
        let name = match number {
            1 => format!("{id}.js"),
            number => format!("{id}-{number}.js"),
        };
        let file = folder.join(&name);
        let made = OpenOptions::new().write(true).create_new(true).open(&file);
        match made {
            Ok(mut made) => made.write_all(scene.as_bytes()).map_err(|error| {
                let _ = fs::remove_file(&file);
                error.to_string()
            })?,
            Err(error) if error.kind() != ErrorKind::AlreadyExists => {
                return Err(error.to_string());
            }
            Err(_) if fs::read(&file).is_ok_and(|there| there == scene.as_bytes()) => {}
            Err(_) => continue,
        }
        return Ok(format!("{FOLDER}/{name}"));
    }
    Err("there are too many versions of it in the graphics folder".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_script_is_copied_once_and_never_over_another() {
        let project = tempfile::tempdir().unwrap();
        let copy = |scene| copy(project.path(), "acme.badge", scene);
        assert_eq!(copy("one").unwrap(), "graphics/acme.badge.js");
        assert_eq!(copy("one").unwrap(), "graphics/acme.badge.js");
        assert_eq!(copy("two").unwrap(), "graphics/acme.badge-2.js");
        let first = project.path().join("graphics/acme.badge.js");
        assert_eq!(fs::read_to_string(first).unwrap(), "one");
    }

    #[test]
    fn a_graphics_folder_that_leads_away_gets_nothing() {
        let (project, elsewhere) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let folder = project.path().join(FOLDER);
        std::os::unix::fs::symlink(elsewhere.path(), &folder).unwrap();
        assert!(copy(project.path(), "acme.badge", "one").is_err());
        assert_eq!(fs::read_dir(elsewhere.path()).unwrap().count(), 0);
        let link = project.path().join("graphics-2");
        fs::remove_file(&folder).unwrap();
        fs::create_dir(&folder).unwrap();
        std::os::unix::fs::symlink(&link, folder.join("acme.badge.js")).unwrap();
        assert_eq!(
            copy(project.path(), "acme.badge", "one").unwrap(),
            "graphics/acme.badge-2.js"
        );
        assert!(!link.exists());
    }
}
