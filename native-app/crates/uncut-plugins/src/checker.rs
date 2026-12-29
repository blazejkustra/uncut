//! What is wrong with a plugin, for the one who makes it.

use std::path::Path;

use uncut_protocol::PluginSource;

use crate::contributions::Reserved;
use crate::discovery::{Place, Plugin, Root, discover};
use crate::folder::Folder;
use crate::install::files::{Limits, check};
use crate::manifest::MANIFEST_FILE;
use crate::shipped::{bundled, catalog};

const PROGRAM_ENDINGS: [&str; 6] = ["ts", "js", "mjs", "cjs", "py", "sh"];

/// Loads one plugin beside those that come with Uncut, and lists all that a user would be told is
/// wrong. Without a plugin, it couldn't be loaded at all.
pub fn check_plugin(folder: &Path, reserved: &Reserved) -> (Option<Plugin>, Vec<String>) {
    let missing = |problem: String| (None, vec![problem]);
    let Some(folder) = folder.canonicalize().ok().filter(|it| it.is_dir()) else {
        return missing(format!("There's no folder at {}.", folder.display()));
    };
    if !folder.join(MANIFEST_FILE).exists() {
        let shown = folder.display();
        return missing(format!("There's no {MANIFEST_FILE} at the top of {shown}."));
    }
    let mut shipped = [bundled(), catalog()].concat();
    let own = Folder::OnDisk(folder.clone());
    let source = shipped.iter().position(|it| is_source_of(&folder, it));
    let is_done_by_uncut =
        source.is_some_and(|place| !shipped[place].shown().contains("/catalog/"));
    let users = match source {
        Some(place) => {
            shipped[place] = own.clone();
            Vec::new()
        }
        None => vec![own.clone()],
    };
    let root = |source, folders| Root {
        source,
        place: Place::These(folders),
    };
    let roots = [
        root(PluginSource::Bundled, shipped),
        root(PluginSource::User, users),
    ];
    let mut found = discover(&roots, reserved);
    if let Some(broken) = found.broken.into_iter().find(|it| it.folder == own) {
        return missing(broken.problem);
    }
    let place = found.plugins.iter().position(|it| it.folder == own);
    let plugin = place.map(|place| found.plugins.swap_remove(place));
    let mut problems = plugin
        .as_ref()
        .map(|it| it.warnings.clone())
        .unwrap_or_default();
    if !is_done_by_uncut {
        problems.extend(plugin.iter().filter_map(missing_program));
    }
    problems.extend(check(&folder, Limits::default()).err().map(|it| it.message));
    (plugin, problems)
}

/// Whether the folder is where a plugin that comes with Uncut is written, in Uncut's repository.
fn is_source_of(folder: &Path, shipped: &Folder) -> bool {
    matches!(shipped, Folder::Shipped(path) if folder.ends_with(Path::new("plugins").join(path)))
}

fn missing_program(plugin: &Plugin) -> Option<String> {
    let program = plugin.manifest.program.as_ref()?;
    let is_script = |argument: &&String| {
        let ending = Path::new(argument).extension().unwrap_or_default();
        !argument.starts_with('-') && PROGRAM_ENDINGS.iter().any(|known| ending == *known)
    };
    let script = program.arguments.iter().find(is_script)?;
    let is_there = plugin.folder.path()?.join(script).is_file();
    (!is_there).then(|| format!("Its program {script} isn't in the folder."))
}
