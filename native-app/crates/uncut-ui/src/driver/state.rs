//! What the window works with, for a test to compare.

use gpui::{App, Context, Window};
use serde_json::{Value, json};

use uncut_model::JsonField as _;

use crate::agent::Piece;
use crate::desk::Section;
use crate::environments::{Environment, Reach};
use crate::mixer::Source;
use crate::preferences::preferences;
use crate::settings::Settings;
use crate::setup::machine;
use crate::shell::Shell;
use crate::timeline::board::Board;
use crate::timeline::incoming::Incoming;
use crate::transport::Transport;
use crate::values::leader;

pub fn of(shell: &Shell, window: &mut Window, cx: &mut Context<Shell>) -> Value {
    let text_selected = gpui_kit::base::TextSelection::selected_text(window, cx);
    let models = &shell.models;
    let arrangement = models.desk.update(cx, |desk, _| desk.sizes_now(window));
    let on_picture = shell.on_picture(cx);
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
            "end": open.board().end,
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
    let (size, corner) = (window.viewport_size(), window.bounds().origin);
    let place = shell.lanes(cx).read(cx).place();
    let place = [
        place.left(),
        place.top(),
        place.size.width,
        place.size.height,
    ];
    json!({
        "window": [f32::from(size.width), f32::from(size.height)],
        "windowAt": [f32::from(corner.x), f32::from(corner.y)],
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
        "cut": session.cut,
        "frame": transport.frame(),
        "skimmed": transport.skimmed(),
        "playing": transport.is_playing(),
        "rate": transport.rate(),
        "waiting": transport.is_waiting(),
        "volume": transport.volume(),
        "source": transport.source().map(|source| json!({
            "media": source.media.id, "frame": transport.source_frame(), "end": source.end,
            "marks": [source.mark_in, source.mark_out], "playing": transport.runs(),
        })),
        "player": player(transport),
        "notes": shell.notes(cx),
        "onPicture": on_picture,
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
        "textSelected": text_selected,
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
        "words": words(shell, cx),
        "analyses": analyses(shell, cx),
        "slip": shell.models.slip.read(cx).told(cx),
        "sounds": sounds(shell, cx),
        "loudness": loudness(shell, cx),
        "stills": shell.models.stills.read(cx).shown().map(stills),
        "glimpse": shell.models.glimpse.read(cx).told(),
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

fn stills(shown: &crate::stills::Shown) -> Value {
    let sides = shown.sides.iter().zip(&shown.images);
    let sides = sides.map(|(side, image)| {
        json!({ "name": side.name, "time": side.time, "frame": side.frame, "drawn": image.is_some() })
    });
    sides.collect()
}

/// The transcript as it is read. Null while its section is closed.
fn words(shell: &Shell, cx: &App) -> Value {
    let models = &shell.models;
    let (model, board) = (models.words.read(cx), models.session.read(cx).kept_board());
    if models.desk.read(cx).section != Section::Transcript {
        return Value::Null;
    }
    let page = model.page();
    let find = |find: Option<crate::words::Find>| find.map(|it| json!([it.count, it.seconds]));
    let view = shell.library().read(cx).transcript().read(cx);
    json!({
        "count": page.words.len(),
        "text": page.text(0..page.words.len().min(200)),
        "blocks": page.blocks.iter().map(|it| json!([it.item, it.words.len()])).collect::<Vec<_>>(),
        "picked": model.picked(),
        "source": model.chosen_source(),
        "media": board.map(|board| model.media(board.desk())),
        "fillers": find(model.fillers),
        "pauses": find(model.pauses),
        "measuring": model.is_measuring,
        "spoken": view.spoken(),
        "places": (0..page.words.len().min(60)).map(|it| view.place_of(it)).collect::<Vec<_>>(),
        "draws": view.draws,
    })
}

fn analyses(shell: &Shell, cx: &App) -> Value {
    let analyses = shell.models.analyses.read(cx);
    let models = analyses.speech_models();
    json!({
        "jobs": analyses.all().iter().map(|job| json!({
            "media": job.media_id, "analyzer": crate::analyses::wire_name(job.analyzer),
            "phase": format!("{:?}", job.phase), "progress": job.progress, "error": job.error,
            "words": crate::analyses::in_words(job),
        })).collect::<Vec<_>>(),
        "model": models.map(|it| &it.selected),
        "ready": models.map(crate::analyses::is_ready),
        "downloads": models.map(|it| &it.downloads),
        "problem": analyses.problem.as_ref().map(ToString::to_string),
        "beats": analyses.beats().iter().map(|(id, it)| (id.clone(), it.len()))
            .collect::<std::collections::BTreeMap<_, _>>(),
    })
}

fn sounds(shell: &Shell, cx: &App) -> Value {
    let (sounds, listening) = (
        shell.models.sounds.read(cx),
        shell.models.listening.read(cx),
    );
    let board = shell.models.session.read(cx).kept_board();
    json!({
        "kind": format!("{:?}", sounds.kind), "source": sounds.source().name(),
        "listed": sounds.list("").len(), "searched": sounds.found().map(|it| &it.words),
        "problem": sounds.problem().map(ToString::to_string),
        "busy": sounds.is_busy(), "adding": sounds.adding,
        "folders": sounds.folders().map(|it| it.len()), "heard": listening.sound(),
        "credits": board.map(|board| uncut_core::library::Credits::of(&board.project).to_text()),
    })
}

fn loudness(shell: &Shell, cx: &App) -> Value {
    let loudness = shell.models.loudness.read(cx);
    json!({
        "gain": loudness.gain_db(), "measuring": loudness.is_measuring(),
        "says": loudness.in_words(cx).0, "problem": loudness.problem().map(ToString::to_string),
    })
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
            "copies": turn.copies.iter().map(|copy| json!({
                "name": copy.name, "isNew": copy.is_new, "edits": copy.edits,
            })).collect::<Vec<_>>(),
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
        "planIsUsers": talk.state().plan.as_ref().map(|plan| plan.is_users),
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
                "duration": clip.duration, "in": clip.source_in, "kind": clip.kind.name(),
                "transition": clip.item.transition_in.as_ref().map(|it| json!([it.module, it.duration])),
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
    let environments = &machine(cx).read(cx).state().environments;
    let is_reached = |it: &&Environment| matches!(it.reach, Reach::Reachable(_));
    let reached = environments.known.iter().filter(is_reached);
    json!({
        "reached": reached.map(|it| &it.name).collect::<Vec<_>>(),
        "page": settings.page().name(),
        "listens": settings.listens(),
        "preferences": preferences(cx),
    })
}

/// What was asked for and isn't here yet.
pub fn waiting_for(shell: &Shell, cx: &App) -> Vec<&'static str> {
    let models = &shell.models;
    let library = shell.library().read(cx);
    let parts = [
        ("a project", models.session.read(cx).is_opening_any()),
        ("stills", models.stills.read(cx).is_waiting()),
        ("a frame of a media", models.glimpse.read(cx).is_waiting()),
        ("an import", models.imports.read(cx).is_waiting()),
        ("thumbnails", models.pictures.read(cx).is_waiting()),
        ("analyses", models.analyses.read(cx).is_waiting()),
        ("the transcript", models.words.read(cx).is_waiting()),
        ("sounds", models.sounds.read(cx).is_waiting()),
        ("a search", models.finder.read(cx).is_waiting()),
        ("elements", models.elements.read(cx).is_reading()),
        ("titles", library.titles().read(cx).is_waiting(cx)),
        ("effects", library.effects().read(cx).is_waiting(cx)),
        ("a move", models.desk.read(cx).is_moving()),
    ];
    let waiting = parts.into_iter().filter(|(_, is_waiting)| *is_waiting);
    waiting.map(|(name, _)| name).collect()
}

pub fn draws(shell: &Shell, cx: &App) -> Value {
    let lanes = shell.lanes(cx);
    let lanes = lanes.read(cx);
    let transcript = shell.library().read(cx).transcript().read(cx).draws;
    json!({
        "window": shell.draws, "timeline": lanes.draws, "clips": lanes.painted.get(),
        "transcript": transcript,
    })
}
