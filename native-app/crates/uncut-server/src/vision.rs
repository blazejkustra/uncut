//! Edits that follow somebody or something in the footage: it is looked at first, and the edit is
//! planned on the project as it is then.

use std::path::Path;
use std::sync::Arc;

use serde_json::Value;
use tokio::runtime::Handle;
use uncut_core::clip_box::Rect;
use uncut_core::plan::{Desk as Planner, Look, Sighted, TrackAsk, Tracked};
use uncut_media::Cancel;
use uncut_model::{JsonField, Project};
use uncut_protocol::{
    Answer, BestSound, LineUpBySound, PutBehind, Reframe, Refusal, SplitAtShots, TrackObject,
    VisionEdited,
};

use crate::copies::{Asking, Copies, NoCopy};
use crate::refusals;
use crate::service::Core;

pub(crate) fn reframe(core: &Arc<Core>, asked: Reframe) -> Answer<VisionEdited> {
    let look = Look::Reframe {
        item: asked.item_id,
        zoom: asked.zoom,
    };
    edit(core, look, "was looked at, so it wasn't reframed")
}

pub(crate) fn put_behind(core: &Arc<Core>, asked: PutBehind) -> Answer<VisionEdited> {
    let look = Look::Behind(asked.item_ids);
    edit(core, look, "was looked at, so the text stays in front")
}

pub(crate) fn split_at_shots(core: &Arc<Core>, asked: SplitAtShots) -> Answer<VisionEdited> {
    let look = Look::SplitAtShots(asked.item_ids);
    edit(core, look, "was looked at, so it wasn't split")
}

pub(crate) fn line_up(core: &Arc<Core>, asked: LineUpBySound) -> Answer<VisionEdited> {
    let look = Look::LineUp {
        items: asked.item_ids,
        sound: asked.sound_id,
    };
    edit(core, look, "was listened to, so nothing was moved")
}

pub(crate) fn track(core: &Arc<Core>, asked: TrackObject) -> Answer<VisionEdited> {
    let area = asked.area;
    let look = Look::Track(TrackAsk {
        item: asked.item_id,
        target: asked.target_id,
        frame: asked.frame,
        area: Rect {
            x: area.x,
            y: area.y,
            w: area.w,
            h: area.h,
        },
        scales: asked.scale == Some(true),
    });
    edit(core, look, "was looked at, so the track wasn't applied")
}

fn edit(core: &Arc<Core>, look: Look, meanwhile: &'static str) -> Answer<VisionEdited> {
    let core = Arc::clone(core);
    Box::pin(async move {
        let opening = core
            .project
            .ask(|desk| desk.opening().ok_or_else(refusals::no_project));
        let opening = opening.await?;
        let project = core
            .shown
            .project()
            .ok_or_else(refusals::no_project)?
            .project;
        let to_see = Planner::new(Arc::clone(&project))
            .to_see(&look)
            .map_err(invalid)?;
        let (item, target) = match &look {
            Look::Reframe { item, .. } => (Some(item.clone()), None),
            Look::Track(ask) => (Some(ask.item.clone()), Some(ask.target.clone())),
            Look::Behind(items) | Look::SplitAtShots(items) | Look::LineUp { items, .. } => {
                (items.first().cloned(), None)
            }
        };
        let asking = Asking {
            folder: opening.folder.clone(),
            project,
            to_see,
            item,
            target,
        };
        let seen = match see(&core.runtime, &core.copies, asking).await {
            Ok(seen) => seen,
            Err(NoCopy::Cancelled) => return Ok(VisionEdited::stopped()),
            Err(NoCopy::Failed(why)) => return Err(failed(why)),
        };
        let edited = core.project.ask(move |desk| {
            let mut planned = Err("nothing was planned".to_owned());
            let mut best_sound = None;
            let plan = |project: &Arc<Project>, _: &Path| -> (Vec<Value>, String) {
                let desk = Planner::new(Arc::clone(project));
                planned = desk.plan_seen(&look, &seen);
                best_sound = planned
                    .as_ref()
                    .ok()
                    .and_then(|tracked| best_sound_after(&desk, tracked, &look));
                let plan = planned.as_ref().map(|tracked| &tracked.plan);
                let ops = plan.map(|plan| plan.ops.iter().map(JsonField::to_value).collect());
                (
                    ops.unwrap_or_default(),
                    plan.map_or_else(|_| String::new(), |plan| plan.summary.clone()),
                )
            };
            let edited = desk.edit_in(&opening, None, plan);
            let Tracked { plan, note } = planned.map_err(invalid)?;
            edited.map_err(|refusal| {
                invalid(format!(
                    "The project changed while the clip {meanwhile}: {}",
                    refusal.message
                ))
            })?;
            Ok(VisionEdited {
                summary: plan.summary,
                note,
                stopped: None,
                best_sound,
            })
        });
        edited.await
    })
}

fn best_sound_after(desk: &Planner, tracked: &Tracked, look: &Look) -> Option<BestSound> {
    let Look::LineUp { items, .. } = look else {
        return None;
    };
    let after = Planner::new(desk.draft(&tracked.plan.ops).ok()?);
    let best = after.sounds_to_use(items).into_iter().next();
    let best = best.filter(|sound| !sound.is_used)?;
    Some(BestSound {
        item_id: best.item,
        name: best.name,
    })
}

/// Waits for it without keeping others waiting. It is stopped when nobody waits any more.
pub(crate) async fn see(
    runtime: &Handle,
    copies: &Arc<Copies>,
    asking: Asking,
) -> Result<Sighted, NoCopy> {
    let cancel = Cancel::default();
    let _guard = CancelOnDrop(cancel.clone());
    let copies = Arc::clone(copies);
    let seeing = runtime.spawn_blocking(move || copies.see(&asking, &cancel));
    let broken = |_| {
        Err(NoCopy::Failed(
            "Looking at the clip was interrupted.".into(),
        ))
    };
    seeing.await.unwrap_or_else(broken)
}

pub(crate) struct CancelOnDrop(pub Cancel);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

fn invalid(why: String) -> Refusal {
    refusals::of_vision("invalid", why)
}

fn failed(why: String) -> Refusal {
    refusals::of_vision("failed", why)
}
