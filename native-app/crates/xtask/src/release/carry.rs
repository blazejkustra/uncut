//! The older Uncut looks for its updates in the newest release, whatever that is. Without its own
//! list there, it would get an error at each look.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;

use super::{RELEASES, told};

pub const LIST: &str = "latest-mac.yml";

#[derive(clap::Args)]
pub struct Args {
    folder: PathBuf,
    /// The release to take them from [default: the newest one]
    #[arg(long)]
    from: Option<String>,
    /// Another place of the releases, for a rehearsal
    #[arg(long, default_value = RELEASES)]
    releases: String,
}

/// The older Uncut's list of its newest version, as electron-builder writes it.
pub struct OldList {
    pub version: String,
    pub zip: String,
    pub sha512: Vec<u8>,
}

impl OldList {
    pub fn read(text: &str) -> anyhow::Result<Self> {
        let field = |name: &str| {
            let mut lines = text.lines();
            let value = lines.find_map(|line| line.strip_prefix(name)?.strip_prefix(": "));
            value.with_context(|| format!("{LIST} has no {name}"))
        };
        Ok(Self {
            version: field("version")?.to_owned(),
            zip: field("path")?.to_owned(),
            sha512: STANDARD.decode(field("sha512")?)?,
        })
    }

    /// With the other half, that lets the app fetch only what changed.
    pub fn files(&self) -> [String; 2] {
        [self.zip.clone(), format!("{}.blockmap", self.zip)]
    }
}

pub fn run(args: &Args) -> anyhow::Result<()> {
    let place = match &args.from {
        Some(tag) => format!("{}/download/{tag}", args.releases),
        None => format!("{}/latest/download", args.releases),
    };
    fs::create_dir_all(&args.folder)?;
    let list = args.folder.join(LIST);
    fetch(&format!("{place}/{LIST}"), &list)?;
    let old = OldList::read(&fs::read_to_string(&list)?)?;
    for name in old.files() {
        fetch(&format!("{place}/{name}"), &args.folder.join(name))?;
    }
    if super::sha512(&args.folder.join(&old.zip))? != old.sha512 {
        bail!("{} isn't the file that {LIST} tells of", old.zip);
    }
    println!("release: carries Uncut {} for the older app", old.version);
    Ok(())
}

fn fetch(address: &str, file: &Path) -> anyhow::Result<()> {
    let options = [
        "--fail",
        "--silent",
        "--show-error",
        "--location",
        "--retry",
        "3",
        "--output",
    ];
    let mut command = Command::new("/usr/bin/curl");
    told(command.args(options).arg(file).arg(address)).with_context(|| address.to_owned())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::OldList;

    #[test]
    fn the_list_of_a_real_release_is_read() {
        let list = OldList::read(
            "version: 0.0.9\nfiles:\n  - url: Uncut-0.0.9-arm64-mac.zip\n    sha512: b3RoZXI=\n    size: 135876484\n  - url: Uncut-0.0.9-20261205-arm64.dmg\n    sha512: b3RoZXI=\n    size: 135818639\npath: Uncut-0.0.9-arm64-mac.zip\nsha512: aGFzaA==\nreleaseDate: '2026-12-05T17:22:30.123Z'\n",
        )
        .unwrap();
        assert_eq!(list.version, "0.0.9");
        assert_eq!(list.sha512, b"hash");
        let [zip, map] = list.files();
        assert_eq!(zip, "Uncut-0.0.9-arm64-mac.zip");
        assert_eq!(map, "Uncut-0.0.9-arm64-mac.zip.blockmap");
    }
}
