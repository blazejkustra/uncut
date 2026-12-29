//! The list of releases that Sparkle reads. The key that signs it never leaves this Mac's keychain:
//! Sparkle's own tool asks for it.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ring::signature::{ED25519, UnparsedPublicKey};

use super::package::Package;
use super::{APPCAST, RELEASES, folder, own_version, read, told};
use crate::cargo;
use crate::packing;

/// Of the key in the keychain. Sparkle's usual name belongs to another app.
const ACCOUNT: &str = "uncut";

#[derive(clap::Args)]
pub struct Args {
    folder: PathBuf,
    #[arg(long, default_value_t = own_version())]
    version: String,
    /// A file with a key made for a rehearsal, in place of the one in the keychain
    #[arg(long)]
    ed_key_file: Option<PathBuf>,
    /// Where the zip will be, for a rehearsal [default: the release of this version]
    #[arg(long)]
    place: Option<String>,
}

/// What the list says of the one version in it.
#[derive(Debug, PartialEq, Eq)]
pub struct Entry {
    pub build: String,
    pub version: String,
    pub oldest_macos: String,
    pub address: String,
    pub length: u64,
    pub signature: String,
}

pub fn run(args: &Args) -> anyhow::Result<()> {
    let folder = folder(&args.folder)?;
    let zip = folder.join(packing::zip_name(&args.version));
    let package = Package::unzipped(&zip)?;
    let version = package.fact("CFBundleShortVersionString")?;
    if version != args.version {
        bail!("the app in {} is version {version}", zip.display());
    }
    let place = args
        .place
        .clone()
        .unwrap_or_else(|| format!("{RELEASES}/download/v{version}"));
    let entry = Entry {
        build: package.fact("CFBundleVersion")?,
        oldest_macos: package.fact("LSMinimumSystemVersion")?,
        address: format!("{place}/{}", packing::zip_name(&version)),
        length: fs::metadata(&zip)?.len(),
        signature: signature(&zip, args.ed_key_file.as_deref())?,
        version,
    };
    verify(&zip, &entry.signature, &package.fact("SUPublicEDKey")?)?;
    let list = folder.join(APPCAST);
    fs::write(&list, entry.list(&now()?))?;
    println!(
        "release: {} offers {}, and the app's key fits its signature",
        list.display(),
        entry.version
    );
    Ok(())
}

fn signature(zip: &Path, key: Option<&Path>) -> anyhow::Result<String> {
    let tool = packing::sparkle_tools(&cargo::workspace_root())?.join("bin/sign_update");
    let mut command = Command::new(tool);
    match key {
        Some(file) => command.arg("--ed-key-file").arg(file),
        None => {
            println!("release: macOS may ask whether sign_update may use the key {ACCOUNT}");
            command.args(["--account", ACCOUNT])
        }
    };
    let said = told(command.arg("-p").arg(zip))?;
    Ok(said.trim().to_owned())
}

/// What Sparkle does before it installs.
pub fn verify(zip: &Path, signature: &str, public_key: &str) -> anyhow::Result<()> {
    let key = STANDARD.decode(public_key).context("the app's key")?;
    let signature = STANDARD.decode(signature).context("the signature")?;
    let key = UnparsedPublicKey::new(&ED25519, key);
    if key.verify(&read(zip)?, &signature).is_err() {
        bail!("the signature isn't by the key that the app was built with");
    }
    Ok(())
}

fn now() -> anyhow::Result<String> {
    let mut date = Command::new("/bin/date");
    date.env("LC_ALL", "C")
        .args(["-u", "+%a, %d %b %Y %H:%M:%S +0000"]);
    Ok(told(&mut date)?.trim().to_owned())
}

impl Entry {
    fn list(&self, date: &str) -> String {
        let Self {
            build,
            version,
            oldest_macos,
            address,
            length,
            signature,
        } = self;
        format!(
            r#"<?xml version="1.0" encoding="utf-8"?>
<rss version="2.0" xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle">
  <channel>
    <title>Uncut</title>
    <item>
      <title>Uncut {version}</title>
      <pubDate>{date}</pubDate>
      <sparkle:version>{build}</sparkle:version>
      <sparkle:shortVersionString>{version}</sparkle:shortVersionString>
      <sparkle:minimumSystemVersion>{oldest_macos}</sparkle:minimumSystemVersion>
      <enclosure url="{address}" length="{length}" type="application/octet-stream" sparkle:edSignature="{signature}"/>
    </item>
  </channel>
</rss>
"#
        )
    }

    /// Reads what `list` wrote.
    pub fn read(list: &str) -> anyhow::Result<Self> {
        let element = |name: &str| between(list, &format!("<{name}>"), &format!("</{name}>"));
        let attribute = |name: &str| between(list, &format!(" {name}=\""), "\"");
        let items = list.matches("<item>").count();
        if items != 1 {
            bail!("it lists {items} versions in place of one");
        }
        Ok(Self {
            build: element("sparkle:version")?,
            version: element("sparkle:shortVersionString")?,
            oldest_macos: element("sparkle:minimumSystemVersion")?,
            address: attribute("url")?,
            length: attribute("length")?.parse()?,
            signature: attribute("sparkle:edSignature")?,
        })
    }
}

fn between(text: &str, before: &str, after: &str) -> anyhow::Result<String> {
    let found = text.split_once(before).and_then(|(_, rest)| {
        let (found, _) = rest.split_once(after)?;
        Some(found.to_owned())
    });
    found.with_context(|| format!("it has no {before}"))
}

#[cfg(test)]
mod tests {
    use super::Entry;

    #[test]
    fn what_is_written_is_what_is_read() {
        let entry = Entry {
            build: "0.1.0".into(),
            version: "0.1.0".into(),
            oldest_macos: "14.0".into(),
            address: "https://example.com/Uncut-0.1.0-arm64-mac.zip".into(),
            length: 61_500_000,
            signature: "c2lnbmF0dXJl".into(),
        };
        let list = entry.list("Tue, 29 Dec 2026 00:00:00 +0000");
        assert_eq!(Entry::read(&list).unwrap(), entry);
        let twice = list.replace("</item>", "</item><item></item>");
        assert!(Entry::read(&twice).is_err());
    }
}
