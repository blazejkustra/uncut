//! Keeping whoever is in the shots in the picture after the film got another shape. The shape is
//! there at once; this follows as soon as the footage was looked at.

use std::sync::Arc;

use tokio::runtime::Handle;
use uncut_core::clip_box::Size;
use uncut_core::people::SeenInMedia;
use uncut_core::plan::people_to_find;
use uncut_media::Cancel;
use uncut_protocol::{Answer, ProjectSnapshot, Refusal};
use uncut_store::session::Edit;

use crate::copies::{Copies, FilmAsking, NoCopy};
use crate::service::{Core, Reshaped};
use crate::vision::CancelOnDrop;

type IsWanted = Box<dyn Fn() -> bool + Send>;

/// Makes the edit, and goes on with the people when it changed the shape of the canvas.
pub(crate) fn edit(core: &Arc<Core>, edit: Edit) -> Answer<ProjectSnapshot> {
    let core = Arc::clone(core);
    let edited = core.project.ask(move |desk| desk.reshape(&edit));
    Box::pin(async move {
        let (snapshot, shape) = edited.await?;
        if let Some(shape) = shape {
            let cancel = core.copies.begin_film();
            core.runtime.spawn(keep(Arc::clone(&core), shape, cancel));
        }
        Ok(snapshot)
    })
}

async fn keep(core: Arc<Core>, shape: Reshaped, cancel: Cancel) {
    let opening = shape.opening.id;
    let open = core.project.ask(move |desk| desk.project_of(opening)).await;
    let Ok(open) = open else {
        return;
    };
    let footage = people_to_find(&open.project, shape.before);
    if footage.is_empty() {
        return;
    }
    let asking = FilmAsking {
        folder: open.folder,
        project: open.project,
        footage,
    };
    let (shown, now) = (Arc::clone(&core.shown), shape.now);
    let is_wanted = Box::new(move || {
        let open = shown.project().filter(|open| open.opening == opening);
        open.is_some_and(|open| Size::of_canvas(&open.project.canvas) == now)
    });
    let copies = &core.copies;
    let seen = see(&core.runtime, copies, asking.clone(), &cancel, is_wanted).await;
    let Ok(seen) = seen else {
        return;
    };
    let kept = core
        .project
        .ask(move |desk| desk.keep_people(&shape, &seen));
    if let Err(refusal) = kept.await {
        copies.fail_film(&asking, &cancel, refusal.message);
    }
}

/// Looks for the people of an agent's film, for as long as the agent waits.
pub(crate) async fn see_for_agent(
    runtime: &Handle,
    copies: &Arc<Copies>,
    asking: FilmAsking,
) -> Result<SeenInMedia, NoCopy> {
    let cancel = Cancel::default();
    let _guard = CancelOnDrop(cancel.clone());
    see(runtime, copies, asking, &cancel, Box::new(|| true)).await
}

async fn see(
    runtime: &Handle,
    copies: &Arc<Copies>,
    asking: FilmAsking,
    cancel: &Cancel,
    is_wanted: IsWanted,
) -> Result<SeenInMedia, NoCopy> {
    let (copies, cancel) = (Arc::clone(copies), cancel.clone());
    let seeing = runtime.spawn_blocking(move || copies.see_film(&asking, &cancel, &is_wanted));
    let broken = |_| Err(NoCopy::Failed("Looking for people was interrupted.".into()));
    seeing.await.unwrap_or_else(broken)
}

pub(crate) fn refusal_of(problem: NoCopy) -> Refusal {
    match problem {
        NoCopy::Cancelled => Refusal::new("cancelled", "It was stopped."),
        NoCopy::Failed(why) => Refusal::new("refused", why),
    }
}
