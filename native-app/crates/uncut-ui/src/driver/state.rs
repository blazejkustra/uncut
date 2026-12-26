//! What the window works with, for a test to compare.

use gpui::{App, Context, Window};
use serde_json::{Value, json};

use uncut_model::JsonField as _;

use crate::shell::Shell;
use crate::timeline::board::Board;
use crate::timeline::incoming::Incoming;
use crate::values::leader;

pub fn of(shell: &Shell, window: &mut Window, cx: &mut Context<Shell>) -> Value {
    let models = &shell.models;
    let arrangement = models.desk.update(cx, |desk, _| desk.sizes_now(window));
    let session = models.session.read(cx);
    let (stage, desk) = (models.stage.read(cx), models.desk.read(cx));
    let (transport, popups) = (models.transport.read(cx), models.popups.read(cx));
    let scale = stage.scale();
    let board = session.kept_board();
    let project = session.open().map(|open| {
        json!({
            "name": open.snapshot.project.name,
            "dir": open.snapshot.dir,
            "revision": open.snapshot.revision,
            "canUndo": open.snapshot.can_undo,
            "canRedo": open.snapshot.can_redo,
            "end": open.board.end,
        })
    });
    let chosen = |board: Option<&Board>| {
        let clip = leader(board?, &session.selected)?;
        Some(clip.item.to_value())
    };
    let track = board.as_deref().and_then(|board| {
        let lane = board.lane_of(session.selected.first()?)?;
        let mut track = lane.track.to_value();
        track.as_object_mut()?.shift_remove("items");
        Some(track)
    });
    let canvas = board
        .as_deref()
        .map(|board| board.project.canvas.to_value());
    let size = window.viewport_size();
    let place = shell.lanes(cx).read(cx).place();
    let place = [
        place.left(),
        place.top(),
        place.size.width,
        place.size.height,
    ];
    json!({
        "window": [f32::from(size.width), f32::from(size.height)],
        "project": project,
        "lanes": board.as_deref().map(lanes),
        "selected": session.selected,
        "item": chosen(board.as_deref()),
        "shown": chosen(session.board().as_deref()),
        "track": track,
        "canvas": canvas,
        "gap": session.gap.as_ref().map(|gap| json!({ "from": gap.from, "to": gap.to })),
        "frame": transport.frame(),
        "playing": transport.is_playing(),
        "rate": transport.rate(),
        "view": desk.view().name(),
        "panels": {
            "library": arrangement.library, "inspector": arrangement.inspector,
            "chat": arrangement.chat, "timeline": arrangement.timeline,
            "drawer": arrangement.drawer, "transport": arrangement.transport,
        },
        "perFrame": scale.per_frame,
        "scroll": scale.scroll,
        "scrollDown": stage.scroll_y,
        "lanesTop": board.as_deref().map(|board| tops(shell, board, cx)),
        "lanesAt": place.map(f32::from),
        "tool": format!("{:?}", stage.tool),
        "copied": crate::clipboard::count(cx),
        "incoming": shell.lanes(cx).read(cx).incoming().map(incoming),
        "snapping": stage.snapping,
        "linking": stage.linking,
        "marks": [stage.mark_in, stage.mark_out],
        "toast": popups.toasts.read(cx).text().map(|text| text.to_string()),
        "sheet": popups.has_sheet(),
        "covered": popups.is_open(),
        "playhead": transport.place().map(|(origin, per_frame, clip)| {
            json!({
                "x": origin + transport.frame() * per_frame,
                "clip": [clip.x, clip.y, clip.w, clip.h],
            })
        }),
    })
}

fn incoming(incoming: &Incoming) -> Value {
    let plan = match &incoming.plan {
        Some(Err(problem)) => return json!({ "problem": problem }),
        Some(Ok(plan)) => plan,
        None => return Value::Null,
    };
    let ghosts = plan.ghosts.iter().map(|ghost| {
        json!({
            "lane": ghost.lane, "new": ghost.is_new, "start": ghost.start,
            "duration": ghost.duration, "name": ghost.name,
        })
    });
    json!({ "snapped": plan.snapped, "ghosts": ghosts.collect::<Vec<_>>() })
}

fn lanes(board: &Board) -> Value {
    let lanes = board.lanes.iter().map(|lane| {
        let clips = lane.clips.iter().map(|clip| {
            json!({
                "id": clip.id(), "name": clip.name.to_string(), "start": clip.start,
                "duration": clip.duration, "in": clip.source_in,
            })
        });
        json!({
            "id": lane.id(), "number": lane.number.to_string(),
            "clips": clips.collect::<Vec<_>>(),
        })
    });
    lanes.collect()
}

/// The top and the height of each lane, from the top of the lanes.
fn tops(shell: &Shell, board: &Board, cx: &App) -> Value {
    let rows = shell.models.stage.read(cx).rows(board);
    let lanes = (0..board.lanes.len()).map(|lane| {
        let (top, height) = rows.get(lane);
        json!([top, height])
    });
    lanes.collect()
}

/// Something was asked for and isn't here yet.
pub fn is_waiting(shell: &Shell, cx: &App) -> bool {
    let models = &shell.models;
    models.session.read(cx).is_busy
        || models.pictures.read(cx).is_waiting()
        || models.desk.read(cx).is_moving()
}

pub fn draws(shell: &Shell, cx: &App) -> Value {
    let lanes = shell.lanes(cx);
    let lanes = lanes.read(cx);
    json!({ "window": shell.draws, "timeline": lanes.draws, "clips": lanes.painted.get() })
}
