//! What the window works with, for a test to compare.

use gpui::{App, Context, Window};
use serde_json::{Value, json};

use uncut_model::JsonField as _;

use crate::agent::Piece;
use crate::mixer::Source;
use crate::preferences::preferences;
use crate::settings::Settings;
use crate::shell::Shell;
use crate::timeline::board::Board;
use crate::timeline::incoming::Incoming;
use crate::transport::Transport;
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
        "firstDrawnAt": shell.first_drawn_ms,
        "project": project,
        "lanes": board.as_deref().map(lanes),
        "selected": session.selected,
        "item": chosen(board.as_deref()),
        "shownEnd": models.transport.read(cx).end(),
        "shown": chosen(session.board().as_deref()),
        "track": track,
        "canvas": canvas,
        "gap": session.gap.as_ref().map(|gap| json!({ "from": gap.from, "to": gap.to })),
        "frame": transport.frame(),
        "playing": transport.is_playing(),
        "rate": transport.rate(),
        "waiting": transport.is_waiting(),
        "volume": transport.volume(),
        "player": player(transport),
        "notes": shell.notes(cx),
        "full": desk.is_full(),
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
        "curves": board.as_deref().map(|board| curves(shell, board, cx)),
        "picked": stage.picked.as_ref().map(|it| json!([it.item, it.curve.name(), it.frame])),
        "tool": format!("{:?}", stage.tool),
        "copied": crate::clipboard::count(cx),
        "incoming": shell.lanes(cx).read(cx).incoming().map(incoming),
        "trouble": session.trouble().map(|it| it.why.to_string()),
        "importing": models.imports.read(cx).progress(cx),
        "snapping": stage.snapping,
        "linking": stage.linking,
        "marks": [stage.mark_in, stage.mark_out],
        "toast": popups.toasts.read(cx).text().map(|text| text.to_string()),
        "sheet": popups.has_sheet(),
        "covered": popups.is_open(),
        "chat": chat(shell, cx),
        "mixer": mixer(shell, cx),
        "exports": models.exports.read(cx).all(),
        "playhead": transport.place().map(|(origin, per_frame, clip)| {
            json!({
                "x": origin + transport.frame() * per_frame,
                "clip": [clip.x, clip.y, clip.w, clip.h],
            })
        }),
    })
}

fn player(transport: &Transport) -> Value {
    let stats = transport.player().stats();
    json!({
        "drawn": stats.drawn,
        "skipped": stats.skipped,
        "late": stats.late,
        "stalledMs": stats.stalled.as_secs_f64() * 1000.0,
        "slowestMs": stats.slowest.as_secs_f64() * 1000.0,
        "lanes": stats.lanes,
    })
}

/// The open lanes of keys: the track's number, what moves, and where they are.
fn curves(shell: &Shell, board: &Board, cx: &App) -> Vec<Value> {
    let rows = &shell.models.stage.read(cx).rows(board);
    let lanes = board.lanes.iter().enumerate().flat_map(|(index, lane)| {
        let curves = rows.curves(index).iter().enumerate();
        let place = move |row| rows.curve_row(index, row);
        curves.map(move |(row, curve)| {
            json!({ "lane": lane.number.to_string(), "name": curve.name(), "at": place(row) })
        })
    });
    lanes.collect()
}

/// The mixes in the project and what the meters show. Null while the lanes are there.
fn mixer(shell: &Shell, cx: &App) -> Value {
    let models = &shell.models;
    if !models.stage.read(cx).shows_mixer {
        return Value::Null;
    }
    let Some(board) = models.session.read(cx).kept_board() else {
        return Value::Null;
    };
    let gauge = shell.mixer(cx).read(cx).gauge.read(cx);
    let tracks = board.project.tracks.iter().map(|track| {
        let mixer = track.mixer.as_ref().map(uncut_model::JsonField::to_value);
        (track.id.clone(), mixer.unwrap_or_default())
    });
    let levels = gauge.bars.iter().map(|(source, bars)| {
        let name = match source {
            Source::Master => "master".to_string(),
            Source::Track(id) => id.clone(),
        };
        (name, json!(bars.db))
    });
    json!({
        "tracks": tracks.collect::<serde_json::Map<_, _>>(),
        "master": board.project.master.as_ref().map(uncut_model::JsonField::to_value),
        "levels": levels.collect::<serde_json::Map<_, _>>(),
        "limiter": gauge.limiter_db,
    })
}

fn chat(shell: &Shell, cx: &App) -> Value {
    let talk = shell.models.talk.read(cx);
    let desk = shell.models.desk.read(cx);
    let agent = talk.agent().cloned().unwrap_or_default();
    let turns = talk.turns();
    let turns = turns.iter().map(|turn| {
        let texts = turn.pieces.iter().filter_map(|piece| match piece {
            Piece::Text { text, .. } => Some(text.clone()),
            _ => None,
        });
        json!({
            "prompt": turn.prompt, "status": format!("{:?}", turn.status),
            "pieces": turn.pieces.len(), "text": texts.collect::<Vec<_>>().join("\n"),
            "chips": turn.chips.iter().map(|chip| &chip.label).collect::<Vec<_>>(),
            "byUser": turn.by_user.len(), "model": turn.model,
            "undo": turn.change.as_ref().map(|change| format!("{:?}", change.undo)),
            "edits": turn.change.as_ref().map_or(0, |change| change.edits.len()),
        })
    });
    json!({
        "agent": agent.name, "agents": talk.state().agents.len(),
        "status": format!("{:?}", agent.status), "queued": agent.queued.as_ref().map(|it| &it.text),
        "chats": agent.chats.len(), "trouble": agent.trouble.map(|it| it.text),
        "requests": agent.requests.iter().map(|it| &it.text).collect::<Vec<_>>(),
        "turns": turns.collect::<Vec<_>>(),
        "chips": talk.chips.iter().map(|chip| &chip.label).collect::<Vec<_>>(),
        "nextModel": talk.model().map(|it| &it.name), "effort": talk.effort().name(),
        "refused": talk.refused(), "access": talk.access().name(), "plan": desk.shows_plan,
        "planApproved": talk.state().plan.as_ref().map(|plan| plan.is_approved),
        "compared": desk.compared, "marked": desk.marked,
        "follows": shell.chat().read(cx).follows(),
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

pub fn of_settings(settings: &Settings, cx: &App) -> Value {
    json!({
        "page": settings.page().name(),
        "listens": settings.listens(),
        "preferences": preferences(cx),
    })
}

/// Something was asked for and isn't here yet.
pub fn is_waiting(shell: &Shell, cx: &App) -> bool {
    let models = &shell.models;
    models.session.read(cx).is_waiting()
        || models.imports.read(cx).is_waiting()
        || models.pictures.read(cx).is_waiting()
        || models.desk.read(cx).is_moving()
}

pub fn draws(shell: &Shell, cx: &App) -> Value {
    let lanes = shell.lanes(cx);
    let lanes = lanes.read(cx);
    json!({ "window": shell.draws, "timeline": lanes.draws, "clips": lanes.painted.get() })
}
