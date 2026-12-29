//! Whether the files of a release fit each other and what they are for.

use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, bail};
use uncut_core::release::Channel;

use super::appcast::{self, Entry};
use super::carry::{LIST, OldList};
use super::package::Package;
use super::report::{Report, same};
use super::{
    APPCAST, CASK, RELEASES, STEADY_IMAGE, ask, folder, image_name, own_version, sha256, sha512,
    told,
};
use crate::packing::{self, OLDEST_MACOS};

const SOURCES: &str = "Contents/Resources/tools/licenses/SOURCES.txt";
const PROGRAMS: [&str; 5] = [
    "Contents/MacOS/uncut",
    "Contents/Resources/tools/bin/ffmpeg",
    "Contents/Resources/tools/bin/ffprobe",
    "Contents/Resources/tools/bin/whisper-cli",
    "Contents/Frameworks/Sparkle.framework/Versions/B/Autoupdate",
];
/// An app that is out with another key can never be updated.
const UPDATE_KEY: &str = "pfzCYmqCDGeEdqVaOFncnDG0NZMME0XpOPhGmawHWvU=";
/// How a program for a Mac with Apple silicon begins, and one for several.
const MACH_O: [[u8; 4]; 2] = [[0xcf, 0xfa, 0xed, 0xfe], [0xca, 0xfe, 0xba, 0xbe]];

#[derive(clap::Args)]
pub struct Args {
    folder: PathBuf,
    #[arg(long, default_value_t = own_version())]
    version: String,
    /// The list for updates is still to come: it is signed on another Mac
    #[arg(long)]
    without_appcast: bool,
    /// A build for this Mac alone: signed by somebody else than Developer ID and not known to Apple
    #[arg(long)]
    rehearsal: bool,
}

struct Release<'a> {
    folder: PathBuf,
    args: &'a Args,
}

pub fn run(args: &Args) -> anyhow::Result<()> {
    let release = Release {
        folder: folder(&args.folder)?,
        args,
    };
    println!(
        "release: Uncut {} in {}",
        args.version,
        args.folder.display()
    );
    let mut report = Report::default();
    let zipped = Package::unzipped(&release.zip());
    let on_image = Package::mounted(&release.image());
    for (name, package) in [("zip", &zipped), ("disk image", &on_image)] {
        match package {
            Ok(package) => release.check_app(name, package, &mut report),
            Err(error) => report.note(name, Err(anyhow::anyhow!("{error:#}"))),
        }
    }
    if let (Ok(zipped), Ok(on_image)) = (&zipped, &on_image) {
        report.note("one app in both", same_app(zipped, on_image));
        report.note("the sources of ffmpeg and whisper", release.sources(zipped));
        if !args.without_appcast {
            report.note(APPCAST, release.appcast(zipped));
        }
    }
    report.note(STEADY_IMAGE, release.steady_image());
    if !args.rehearsal {
        report.note("the disk image's approval", release.image_is_approved());
    }
    report.note(CASK, release.cask());
    report.note("the older app's version", release.older_app());
    report.note("nothing else in the folder", release.nothing_else());
    report.end()
}

impl Release<'_> {
    fn version(&self) -> &str {
        &self.args.version
    }

    fn zip(&self) -> PathBuf {
        self.folder.join(packing::zip_name(self.version()))
    }

    fn image(&self) -> PathBuf {
        self.folder.join(image_name(self.version()))
    }

    fn check_app(&self, name: &str, package: &Package, report: &mut Report) {
        let version = self.version_of(package);
        report.note(&format!("{name}: version and macOS"), version);
        report.note(&format!("{name}: updates"), self.updates(package));
        let signatures = self.signatures(&package.app());
        report.note(&format!("{name}: signatures"), signatures);
        if !self.args.rehearsal {
            let approval = is_approved(&package.app(), &["--type", "execute"]);
            report.note(&format!("{name}: Apple's approval"), approval);
        }
    }

    fn version_of(&self, package: &Package) -> anyhow::Result<()> {
        let facts = [
            ("CFBundleShortVersionString", self.version()),
            ("CFBundleVersion", self.version()),
            ("CFBundleIdentifier", Channel::Stable.bundle_id()),
            ("LSMinimumSystemVersion", OLDEST_MACOS),
        ];
        for (fact, expected) in facts {
            same(fact, &package.fact(fact)?, expected)?;
        }
        let program = package.app().join(PROGRAMS[0]);
        let built = told(
            Command::new("/usr/bin/vtool")
                .arg("-show-build")
                .arg(&program),
        )?;
        let oldest = built
            .lines()
            .find_map(|line| line.trim().strip_prefix("minos "));
        same(
            "the program's oldest macOS",
            oldest.unwrap_or_default(),
            OLDEST_MACOS,
        )
    }

    fn updates(&self, package: &Package) -> anyhow::Result<()> {
        let feed = Channel::Stable.feed().unwrap_or_default();
        let feed = format!("{RELEASES}/latest/download/{feed}");
        same("the list it reads", &package.fact("SUFeedURL")?, &feed)?;
        let key = package.fact("SUPublicEDKey")?;
        if self.args.rehearsal {
            return Ok(());
        }
        same("the key of its updates", &key, UPDATE_KEY)
    }

    fn signatures(&self, app: &Path) -> anyhow::Result<()> {
        let mut verify = Command::new("/usr/bin/codesign");
        told(verify.args(["--verify", "--deep", "--strict"]).arg(app))?;
        let team = field(&signature_of(app)?, "TeamIdentifier=");
        let team = team.context("the app has no team")?;
        let programs = programs_in(app)?;
        for expected in PROGRAMS {
            if !programs.contains(&app.join(expected)) {
                bail!("{expected} isn't there");
            }
        }
        for program in &programs {
            let name = program.strip_prefix(app)?.display();
            self.check_signature(&signature_of(program)?, &team)
                .with_context(|| name.to_string())?;
        }
        Ok(())
    }

    fn check_signature(&self, about: &str, team: &str) -> anyhow::Result<()> {
        let own = field(about, "TeamIdentifier=").unwrap_or_default();
        if own != team {
            bail!("another team than the app's signed it");
        }
        if !about.contains("(runtime)") {
            bail!("it has no hardened runtime");
        }
        if self.args.rehearsal {
            return Ok(());
        }
        if !about.contains("Authority=Developer ID Application") {
            bail!("it isn't signed with a Developer ID");
        }
        if !about.contains("\nTimestamp=") {
            bail!("its signature has no time from Apple");
        }
        Ok(())
    }

    fn sources(&self, package: &Package) -> anyhow::Result<()> {
        for name in source_names(package)? {
            let file = self.folder.join(&name);
            let text = fs::read_to_string(package.app().join(SOURCES))?;
            let sum = sha256(&file)?;
            if !text.contains(&sum) {
                bail!("{name} isn't the file that SOURCES.txt tells of");
            }
        }
        Ok(())
    }

    fn appcast(&self, package: &Package) -> anyhow::Result<()> {
        let text = fs::read_to_string(self.folder.join(APPCAST)).context("missing")?;
        let entry = Entry::read(&text)?;
        same("the version", &entry.version, self.version())?;
        let build = package.fact("CFBundleVersion")?;
        same("the build", &entry.build, &build)?;
        same("the oldest macOS", &entry.oldest_macos, OLDEST_MACOS)?;
        let length = fs::metadata(self.zip())?.len();
        same("the length", &entry.length.to_string(), &length.to_string())?;
        if !self.args.rehearsal {
            let name = packing::zip_name(self.version());
            let address = format!("{RELEASES}/download/v{}/{name}", self.version());
            same("the address", &entry.address, &address)?;
        }
        appcast::verify(
            &self.zip(),
            &entry.signature,
            &package.fact("SUPublicEDKey")?,
        )
    }

    fn steady_image(&self) -> anyhow::Result<()> {
        let steady = sha256(&self.folder.join(STEADY_IMAGE))?;
        same("its sum", &steady, &sha256(&self.image())?)
    }

    fn image_is_approved(&self) -> anyhow::Result<()> {
        let kind = ["--type", "open", "--context", "context:primary-signature"];
        is_approved(&self.image(), &kind)
    }

    fn cask(&self) -> anyhow::Result<()> {
        let text = fs::read_to_string(self.folder.join(CASK)).context("missing")?;
        let zip = packing::zip_name("#{version}");
        let lines = [
            format!("version \"{}\"", self.version()),
            format!("sha256 \"{}\"", sha256(&self.zip())?),
            format!("url \"{RELEASES}/download/v#{{version}}/{zip}\""),
            "depends_on macos: :sonoma".to_owned(),
        ];
        for line in lines {
            if !text.lines().any(|found| found.trim() == line) {
                bail!("it has no line {line}");
            }
        }
        Ok(())
    }

    fn older_app(&self) -> anyhow::Result<()> {
        let text = fs::read_to_string(self.folder.join(LIST))
            .context("missing, so the older app would stop finding updates")?;
        let old = OldList::read(&text)?;
        if !old.version.starts_with("0.0.") {
            let version = &old.version;
            bail!("{LIST} offers {version}, which the older app would install over itself");
        }
        for name in old.files() {
            if !self.folder.join(&name).is_file() {
                bail!("{name} is missing");
            }
        }
        if sha512(&self.folder.join(&old.zip))? != old.sha512 {
            bail!("{} isn't the file that {LIST} tells of", old.zip);
        }
        Ok(())
    }

    fn nothing_else(&self) -> anyhow::Result<()> {
        let mut known = BTreeSet::from([
            packing::zip_name(self.version()),
            image_name(self.version()),
            STEADY_IMAGE.to_owned(),
            CASK.to_owned(),
            APPCAST.to_owned(),
            LIST.to_owned(),
        ]);
        if let Ok(text) = fs::read_to_string(self.folder.join(LIST)) {
            known.extend(OldList::read(&text)?.files());
        }
        if let Ok(package) = Package::unzipped(&self.zip()) {
            known.extend(source_names(&package)?);
        }
        for entry in fs::read_dir(&self.folder)? {
            let name = entry?.file_name().to_string_lossy().into_owned();
            if !known.contains(&name) {
                bail!("{name} would be published too");
            }
        }
        Ok(())
    }
}

fn same_app(one: &Package, other: &Package) -> anyhow::Result<()> {
    let hash = |package: &Package| {
        let about = signature_of(&package.app())?;
        field(&about, "CDHash=").context("the app has no hash")
    };
    same("the disk image's app", &hash(other)?, &hash(one)?)
}

/// The names of the archives, as they end the addresses in SOURCES.txt.
fn source_names(package: &Package) -> anyhow::Result<Vec<String>> {
    let text = fs::read_to_string(package.app().join(SOURCES))?;
    let mut programs = Vec::new();
    let mut before = "";
    for line in text.lines() {
        if line.trim().starts_with("https://") && line.contains(".tar.") {
            let ending = line.rsplit_once(".tar.").map_or("", |(_, ending)| ending);
            programs.push(format!("{}.tar.{ending}", before.replace(' ', "-")));
        }
        before = line;
    }
    if programs.is_empty() {
        bail!("SOURCES.txt names no archives");
    }
    Ok(programs)
}

fn signature_of(path: &Path) -> anyhow::Result<String> {
    told(Command::new("/usr/bin/codesign").arg("-dvvv").arg(path))
}

fn field(about: &str, name: &str) -> Option<String> {
    let mut lines = about.lines();
    lines.find_map(|line| line.strip_prefix(name).map(str::to_owned))
}

fn is_approved(file: &Path, kind: &[&str]) -> anyhow::Result<()> {
    let mut stapler = Command::new("/usr/bin/xcrun");
    told(stapler.args(["stapler", "validate"]).arg(file)).context("it has no ticket")?;
    let mut gatekeeper = Command::new("/usr/sbin/spctl");
    let (is_accepted, text) = ask(gatekeeper.args(["--assess", "-vv"]).args(kind).arg(file))?;
    if !is_accepted || !text.contains("source=Notarized Developer ID") {
        bail!("Gatekeeper says {}", text.trim());
    }
    Ok(())
}

fn programs_in(folder: &Path) -> anyhow::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            found.extend(programs_in(&entry.path())?);
        } else if kind.is_file() && is_program(&entry.path())? {
            found.push(entry.path());
        }
    }
    Ok(found)
}

fn is_program(file: &Path) -> anyhow::Result<bool> {
    let mut start = [0; 4];
    let is_long_enough = fs::File::open(file)?.read(&mut start)? == start.len();
    Ok(is_long_enough && MACH_O.contains(&start))
}
