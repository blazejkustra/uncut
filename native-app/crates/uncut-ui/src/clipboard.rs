//! The items that were cut or copied. All windows share them; macOS's own clipboard keeps its
//! text, as items are no text.

use std::path::Path;
use std::sync::Arc;

use gpui::{App, ClipboardEntry, ClipboardItem, Global, Window};
use uncut_protocol::Import;

use crate::app::is_driven;
use crate::desk::Models;
use crate::timeline::lanes::import_from_this_mac;
use crate::timeline::plan::{Copied, Origin, delete, paste_from};

#[derive(Default)]
pub struct Clipboard {
    copied: Vec<Copied>,
    /// Where they come from.
    origin: Option<Origin>,
    /// What macOS's clipboard had then. Files that were copied later are newer than the items.
    system: Option<ClipboardItem>,
}

impl Global for Clipboard {}

pub fn has_items(cx: &App) -> bool {
    cx.try_global::<Clipboard>()
        .is_some_and(|clipboard| !clipboard.copied.is_empty())
}

#[cfg(feature = "driver")]
pub fn count(cx: &App) -> usize {
    cx.try_global::<Clipboard>()
        .map_or(0, |clipboard| clipboard.copied.len())
}

/// Keeps the selection. False if nothing in it can be copied.
pub fn copy_selected(models: &Models, cx: &mut App) -> bool {
    let session = models.session.read(cx);
    let (Some(board), Some(open)) = (session.kept_board(), session.open()) else {
        return false;
    };
    let copied = board.desk().copy(&session.selected);
    let origin = Some(Origin {
        project: Arc::clone(board.desk().project()),
        folder: open.snapshot.dir.clone().into(),
    });
    let has_any = !copied.is_empty();
    if has_any {
        let system = of_system(cx);
        *cx.default_global::<Clipboard>() = Clipboard {
            copied,
            origin,
            system,
        };
    }
    has_any
}

/// A driven app leaves the clipboard of the person at this Mac alone.
pub fn of_system(cx: &App) -> Option<ClipboardItem> {
    (!is_driven(cx)).then(|| cx.read_from_clipboard()).flatten()
}

fn files_of(item: &ClipboardItem) -> Vec<String> {
    let paths = item.entries().iter().filter_map(|entry| match entry {
        ClipboardEntry::ExternalPaths(paths) => Some(paths.paths()),
        _ => None,
    });
    let paths = paths.flatten().map(|path| path.display().to_string());
    paths.collect()
}

/// Imports files that were copied in Finder. False when there are none, or items are newer.
pub fn import_copied(
    item: Option<ClipboardItem>,
    models: &Models,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let clipboard = cx.try_global::<Clipboard>();
    let is_older = clipboard.is_some_and(|it| !it.copied.is_empty() && it.system == item);
    let paths = item.as_ref().map(files_of).unwrap_or_default();
    if is_older || paths.is_empty() || models.session.read(cx).open().is_none() {
        return false;
    }
    import_from_this_mac(models, Import { paths, drop: None }, window, cx);
    true
}

pub fn cut_selected(models: &Models, window: &mut Window, cx: &mut App) {
    if !copy_selected(models, cx) {
        return;
    }
    models.session.update(cx, |session, cx| {
        if let Some(board) = session.kept_board() {
            let plan = delete(&board, &session.selected).map(|mut plan| {
                plan.summary = plan.summary.replacen("Delete", "Cut", 1);
                plan
            });
            session.edit(plan, window, cx);
        }
    });
}

pub fn paste_at(frame: f64, models: &Models, window: &mut Window, cx: &mut App) {
    let clipboard = cx.try_global::<Clipboard>();
    let Some((copied, origin)) =
        clipboard.and_then(|it| Some((it.copied.clone(), it.origin.clone()?)))
    else {
        return;
    };
    models.session.update(cx, |session, cx| {
        let (Some(board), Some(open)) = (session.kept_board(), session.open()) else {
            return;
        };
        let folder = Path::new(&open.snapshot.dir);
        let plan = paste_from(&board, &origin, &copied, folder, frame);
        session.edit(plan, window, cx);
    });
}
