use std::path::PathBuf;

use uncut_media::{Poster, find_poster};
use uncut_model::Media;
use uncut_protocol::Answer;

use crate::refusals;
use crate::service::{Core, ShownProject};

/// The media of the open project that have a poster.
pub(crate) fn list(core: &Core) -> Answer<Vec<String>> {
    let shown = core.project.ask({
        let shown = core.shown.clone();
        move |_| Ok(shown.project())
    });
    let runtime = core.runtime.clone();
    Box::pin(async move {
        let Some(open) = shown.await? else {
            return Ok(Vec::new());
        };
        let listed = runtime.spawn_blocking(move || with_posters(&open));
        listed.await.map_err(|_| refusals::closing())
    })
}

fn with_posters(open: &ShownProject) -> Vec<String> {
    let media = open.project.media.iter();
    let media = media.filter(|media| poster_of(open, media).is_some());
    media.map(|media| media.id.clone()).collect()
}

/// The poster of a media that the open project lists.
pub(crate) fn find(open: &ShownProject, id: &str) -> Option<PathBuf> {
    let media = open.project.media.iter().find(|media| media.id == id)?;
    poster_of(open, media)
}

fn poster_of(open: &ShownProject, media: &Media) -> Option<PathBuf> {
    find_poster(&Poster {
        project: &open.folder,
        media_id: &media.id,
        path: &open.folder.join(&media.path),
        kind: media.kind,
        seconds: None,
        colour: None,
    })
}
