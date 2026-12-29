//! Argent used to be a part of Uncut. It stays with those who recorded with it, as a plugin that
//! they can remove.

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::channel;

use tokio::runtime::Handle;
use uncut_plugins::Plugins;
use uncut_store::{Recents, Settings};

use super::argent::MODULE;

const DONE: &str = "argentIsPlugin";

/// Blocks for as long as it takes to copy the plugin, and only once for a data folder.
pub(crate) fn keep_for_its_users(plugins: &Arc<Plugins>, data_folder: &Path, runtime: &Handle) {
    if !Settings::in_folder(data_folder).is_first(DONE) || !was_used(data_folder) {
        return;
    }
    let (plugins, (tell, done)) = (Arc::clone(plugins), channel());
    runtime.spawn(async move {
        if let Err(error) = plugins.enable(MODULE).await {
            tracing::warn!("Argent wasn't kept: {}", error.message);
        }
        tell.send(()).ok();
    });
    done.recv().ok();
}

fn was_used(data_folder: &Path) -> bool {
    let recents = Recents::in_folder(data_folder).all();
    let module = format!("\"{MODULE}\"");
    recents.iter().any(|recent| {
        let project = fs::read_to_string(recent.folder.join("project.json"));
        project.is_ok_and(|project| project.contains(&module))
    })
}
