//! Keeps the folders of whoever builds the app out of it: they hold a person's name.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, bail};

use super::Plan;

/// Compilers write the short name in place of the folder. The last one that fits a path counts.
fn short_names(plan: &Plan) -> anyhow::Result<Vec<(PathBuf, &'static str)>> {
    let home = home()?;
    let crates = std::env::var_os("CARGO_HOME").map_or_else(|| home.join(".cargo"), PathBuf::from);
    let sysroot = Command::new("rustc")
        .args(["--print", "sysroot"])
        .current_dir(&plan.root)
        .output()?;
    let sysroot = String::from_utf8(sysroot.stdout)?;
    let repository = plan.root.parent().unwrap_or(&plan.root).to_path_buf();
    Ok(vec![
        (home, "home"),
        (crates, "cargo"),
        (PathBuf::from(sysroot.trim()), "rust"),
        (repository, "uncut"),
    ])
}

pub fn hide(plan: &Plan, build: &mut Command) -> anyhow::Result<()> {
    let names = short_names(plan)?;
    let flags = |flag: &str, between: &str| {
        let flags = names
            .iter()
            .map(|(folder, name)| format!("{flag}={}={name}", folder.display()));
        flags.collect::<Vec<_>>().join(between)
    };
    build.env(
        "CARGO_ENCODED_RUSTFLAGS",
        flags("--remap-path-prefix", "\u{1f}"),
    );
    // Added to CFLAGS, which .cargo/config.toml sets.
    for language in ["CFLAGS", "CXXFLAGS"] {
        let name = format!("{language}_aarch64_apple_darwin");
        build.env(name, flags("-ffile-prefix-map", " "));
    }
    Ok(())
}

pub fn check(app: &Path) -> anyhow::Result<()> {
    let telling = files_with(&home()?.to_string_lossy(), app)?;
    if !telling.is_empty() {
        bail!("the path of your home folder is in\n{}", telling.trim_end());
    }
    Ok(())
}

fn home() -> anyhow::Result<PathBuf> {
    std::env::home_dir().context("this account has no home folder")
}

fn files_with(text: &str, folder: &Path) -> anyhow::Result<String> {
    let found = Command::new("/usr/bin/grep")
        .env("LC_ALL", "C")
        .args(["-rlF", "-e", text])
        .arg(folder)
        .output()?;
    if !matches!(found.status.code(), Some(0 | 1)) {
        bail!("grep: {}", String::from_utf8_lossy(&found.stderr));
    }
    Ok(String::from_utf8_lossy(&found.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::files_with;

    #[test]
    fn a_folder_name_inside_a_program_is_found() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("Contents/program");
        std::fs::create_dir(folder.path().join("Contents")).unwrap();
        std::fs::write(&program, b"\0\xff\xfe/Users/somebody/crate/src/lib.rs\0").unwrap();
        std::fs::write(folder.path().join("clean"), b"\0/Users/other\0").unwrap();
        let found = files_with("/Users/somebody", folder.path()).unwrap();
        assert_eq!(found.trim_end(), program.to_string_lossy());
        assert_eq!(files_with("/Users/nobody", folder.path()).unwrap(), "");
    }
}
