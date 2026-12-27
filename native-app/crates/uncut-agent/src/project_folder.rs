//! Folders of a project that Uncut writes to for its agents.

use std::path::{Path, PathBuf};
use std::{fs, io};

/// Made when it isn't there. Refused when it leads out of the project.
pub fn project_folder(project: &Path, name: &str) -> io::Result<PathBuf> {
    let folder = project.join(name);
    fs::create_dir_all(&folder)?;
    match is_in_project(project, &folder) {
        true => Ok(folder),
        false => Err(io::Error::other(format!(
            "The project's {name} folder points outside the project."
        ))),
    }
}

pub fn is_in_project(project: &Path, folder: &Path) -> bool {
    let (Ok(project), Ok(folder)) = (project.canonicalize(), folder.canonicalize()) else {
        return false;
    };
    folder != project && folder.starts_with(&project)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn a_folder_that_leads_out_of_the_project_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        let project = folder.path().join("project");
        let elsewhere = folder.path().join("elsewhere");
        fs::create_dir(&project).unwrap();
        fs::create_dir(&elsewhere).unwrap();
        assert!(project_folder(&project, ".cache/pictures").is_ok());
        symlink(&elsewhere, project.join("graphics")).unwrap();
        assert!(project_folder(&project, "graphics").is_err());
        assert!(project_folder(&project, "graphics/inner").is_err());
        assert!(!is_in_project(&project, &project.join("gone")));
    }
}
