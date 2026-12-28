//! Files of this Mac on their way into the project.

use std::path::PathBuf;

use gpui::{App, ExternalPaths, Window};
use uncut_protocol::{Import, MediaImport, call};

use crate::away;
use crate::desk::{Models, Section};
use crate::imports::is_table;
use crate::menus::open_library;
use crate::parts::{Popups, Toast};

pub fn names_of(paths: &ExternalPaths) -> Vec<String> {
    let paths = paths.paths().iter();
    paths.map(|path| path.display().to_string()).collect()
}

/// Files that were dropped or copied on this Mac, which may not be where the project is.
pub fn import_from_this_mac(
    models: &Models,
    mut import: Import,
    window: &mut Window,
    cx: &mut App,
) {
    if crate::shell::take_notes(&mut import.paths, models, window, cx) {
        return;
    }
    let is_shown = |path: &String| !is_table(path);
    if import.drop.is_none() && import.paths.iter().any(is_shown) {
        open_library(Section::Media, models, window, cx);
    }
    let models = models.clone();
    let files = import.paths.iter().map(PathBuf::from).collect();
    away::bring(files, window, cx, move |files, window, cx| {
        let paths = files.iter().map(|path| path.display().to_string());
        let import = Import {
            paths: paths.collect(),
            ..import
        };
        import_files(&models, import, window, cx);
    });
}

pub fn import_files(models: &Models, mut import: Import, window: &mut Window, cx: &mut App) {
    let is_here = away::of(window, cx).is_none();
    if is_here && crate::shell::take_notes(&mut import.paths, models, window, cx) {
        return;
    }
    let paths = import.paths.clone();
    let answer = call::<MediaImport>(&models.session.read(cx).client, import);
    let open = models.session.read(cx).open();
    let project = open.map_or(String::new(), |open| open.snapshot.dir.clone());
    models.imports.update(cx, |_, cx| {
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            this.update_in(cx, |this, window, cx| match answer {
                Ok(started) => {
                    this.expect_tables(&started.job_id, &paths, window, cx);
                    this.announce(started.job_id, paths.len(), window, cx);
                }
                Err(refusal) => {
                    Popups::toast(Toast::error(refusal.message).of(project), window, cx);
                }
            })
            .ok();
        })
        .detach();
    });
}
