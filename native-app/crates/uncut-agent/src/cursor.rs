//! Where an agent works, for the marks the interface draws: each tool call points at what it
//! touches. Kept only while the turn runs.

use std::collections::VecDeque;
use std::sync::Arc;

use serde_json::Value;
use uncut_compat::number::round;
use uncut_core::Layout;
use uncut_model::{Project, TrackRole};
use uncut_protocol::agent::{
    AgentCursor, CriticStatus, CursorChild, CursorPlace, CursorStop, CursorTarget, ItemPart,
    TurnItem,
};

use crate::js::patterns;
use crate::tools::takes_project;

/// Enough for an interface to show between two states.
const MOST_STOPS: usize = 6;

patterns! {
    WORD = r"^w?(\d+)$";
}

/// The stops of a running turn, and its helpers that still work.
#[derive(Debug, Default)]
pub struct Trail {
    count: usize,
    stops: VecDeque<CursorStop>,
    children: Vec<CursorChild>,
}

pub struct Call<'a> {
    pub id: &'a str,
    /// Its place in the turn's items.
    pub step: usize,
    pub tool: &'a str,
    pub input: &'a Value,
    pub label: String,
}

impl Trail {
    pub fn follow(&mut self, call: Call<'_>, project: Option<&Arc<Project>>) {
        let target = target(call.tool, call.input, project);
        let summary = text(&call.input["summary"]).map(str::trim);
        let summary = summary.filter(|words| call.tool == "timeline_edit" && !words.is_empty());
        self.count += 1;
        self.stops.push_back(CursorStop {
            seq: self.count,
            step: call.step,
            label: summary.map_or(call.label, str::to_string),
            target,
        });
        if self.stops.len() > MOST_STOPS {
            self.stops.pop_front();
        }
        if matches!(call.tool, "Task" | "Agent") {
            let task = text(&call.input["description"]).map(str::trim);
            let label = task.filter(|task| !task.is_empty()).unwrap_or("Subagent");
            self.children.retain(|child| child.id != call.id);
            self.children.push(CursorChild {
                id: call.id.to_string(),
                label: label.to_string(),
                target: None,
            });
        }
    }

    /// A call that a helper made.
    pub fn follow_child(
        &mut self,
        parent: &str,
        tool: &str,
        input: &Value,
        project: Option<&Arc<Project>>,
    ) {
        if let Some(child) = self.children.iter_mut().find(|child| child.id == parent) {
            let target = target(tool, input, project);
            let is_place = !matches!(target.kind, CursorPlace::Park | CursorPlace::Stay);
            child.target = is_place.then_some(target);
        }
    }

    pub fn end_call(&mut self, id: &str) {
        self.children.retain(|child| child.id != id);
    }

    /// With a helper for each round of the critic that runs.
    pub fn view(&self, turn_id: &str, items: &[TurnItem]) -> AgentCursor {
        let critics = items.iter().filter_map(|item| {
            let critic = item.card.as_ref()?.critic.as_ref()?;
            let round = uncut_compat::number::to_text(critic.round);
            (critic.status == CriticStatus::Running).then(|| CursorChild {
                id: format!("critic-{round}"),
                label: format!("Critic, round {round}"),
                target: None,
            })
        });
        AgentCursor {
            turn_id: turn_id.to_string(),
            stops: self.stops.iter().cloned().collect(),
            children: self.children.iter().cloned().chain(critics).collect(),
        }
    }
}

fn target(tool: &str, input: &Value, project: Option<&Arc<Project>>) -> CursorTarget {
    if takes_project(tool) && input["project"].is_string() {
        return CursorTarget::default();
    }
    let place = Place { project };
    let item = text(&input["item"]);
    let centre_of_item = || item.map(|item| place.of_item(item, ItemPart::Centre));
    let found = match tool {
        "timeline_edit" => list(&input["ops"]).find_map(|op| place.of_op(op)),
        "project_read" => {
            let first = list(&input["items"]).find_map(Value::as_str);
            let item = || first.map(|item| place.of_item(item, ItemPart::Centre));
            range(&input["range"]).or_else(item)
        }
        "render_frames" => {
            let run = &input["run"];
            let run = run["start"].as_f64().map(|start| {
                let count = run["count"].as_f64().unwrap_or(1.0);
                over_the_picture(start, start + count - 1.0)
            });
            run.or_else(|| frames(&input["frames"]))
        }
        "contact_sheet" if text(&input["media"]).is_some() => None,
        "contact_sheet" => {
            range(&input["range"]).or_else(|| Some(time(0.0, place.end_of_project())))
        }
        "measure" => {
            let first = list(&input["items"]).find_map(Value::as_str);
            let item = first.map(|item| place.of_item(item, ItemPart::Centre));
            item.or_else(|| frames(&input["frames"]))
        }
        "transcript_read" | "transcript_edit" => Some(words(input)),
        "beat_grid" => range(&input["range"]).or_else(centre_of_item),
        "captions_make" | "captions_translate" | "graphic_elements" | "graphic_element_edit" => {
            centre_of_item()
        }
        "ui_show" => {
            let first = list(&input["select"]).find_map(Value::as_str);
            let item = first.map(|item| place.of_item(item, ItemPart::Centre));
            item.or_else(|| Some(time(input["frame"].as_f64()?, None)))
        }
        "ask_user" | "review_submit" | "Task" | "Agent" => Some(CursorTarget {
            kind: CursorPlace::Stay,
            ..CursorTarget::default()
        }),
        _ => None,
    };
    found.unwrap_or_default()
}

/// Where things are in the project now.
struct Place<'a> {
    project: Option<&'a Arc<Project>>,
}

struct Placed {
    track: String,
    start: f64,
    duration: f64,
}

impl Place<'_> {
    fn placed(&self, id: &str) -> Option<Placed> {
        let project = self.project?;
        let layout = Layout::new(&project.tracks);
        for (at, track) in project.tracks.iter().enumerate() {
            if let Some(index) = track.items.iter().position(|item| item.id == id) {
                return Some(Placed {
                    track: track.id.clone(),
                    start: layout.starts(at)[index],
                    duration: track.items[index].duration,
                });
            }
        }
        None
    }

    fn end_of_project(&self) -> Option<f64> {
        self.project
            .map(|project| Layout::new(&project.tracks).duration)
    }

    fn of_item(&self, id: &str, part: ItemPart) -> CursorTarget {
        let target = CursorTarget {
            kind: CursorPlace::Item,
            item: Some(id.to_string()),
            at: Some(part),
            ..CursorTarget::default()
        };
        let Some(placed) = self.placed(id) else {
            return target;
        };
        let into = match part {
            ItemPart::Start => 0.0,
            ItemPart::End => placed.duration,
            ItemPart::Centre => placed.duration / 2.0,
        };
        CursorTarget {
            frame: Some(round(placed.start + into)),
            track: Some(placed.track),
            ..target
        }
    }

    fn inside_item(&self, id: &str, offset: f64) -> CursorTarget {
        let placed = self.placed(id);
        CursorTarget {
            kind: CursorPlace::Item,
            item: Some(id.to_string()),
            offset: Some(offset),
            frame: placed.as_ref().map(|placed| placed.start + offset),
            track: placed.map(|placed| placed.track),
            ..CursorTarget::default()
        }
    }

    /// None for an op with nothing on the timeline.
    fn of_op(&self, op: &Value) -> Option<CursorTarget> {
        let item = text(&op["item"]);
        let track = text(&op["track"]).or_else(|| text(&op["track"]["id"]));
        let part = |part| item.map(|item| self.of_item(item, part));
        let into = |offset: Option<f64>| match (item, offset) {
            (Some(item), Some(offset)) => Some(self.inside_item(item, offset)),
            _ => part(ItemPart::Centre),
        };
        match text(&op["op"]).unwrap_or_default() {
            "trim_item" if op["edge"] == "start" => part(ItemPart::Start),
            "trim_item" | "roll_edit" => part(ItemPart::End),
            "set_transition" => part(ItemPart::Start),
            "split_item" => into(op["at"].as_f64()),
            "replace_range" => {
                let start = item
                    .and_then(|item| self.placed(item))
                    .map(|placed| placed.start);
                let from = op["from"].as_f64();
                into(start.zip(from).map(|(start, from)| (from - start).max(0.0)))
            }
            "place_item" if item.is_some() => part(ItemPart::Centre),
            "insert_item" | "place_item" => new_item(
                text(&op["item"]["id"]),
                track,
                self.start_of_insert(op, track),
            ),
            "insert_text" => new_item(text(&op["id"]), None, op["start"].as_f64()),
            "insert_device_frame" => new_item(text(&op["clipId"]), None, op["start"].as_f64()),
            "nest_items" | "split_at_shots" | "text_behind_subject" => {
                let mut items = list(&op["items"]).chain(list(&op["texts"]));
                let first = items.find_map(Value::as_str)?;
                Some(self.of_item(first, ItemPart::Centre))
            }
            "add_track" | "update_track" | "delete_track" => track.map(|track| CursorTarget {
                kind: CursorPlace::Track,
                track: Some(track.to_string()),
                ..CursorTarget::default()
            }),
            _ => part(ItemPart::Centre),
        }
    }

    /// On the main track an item lands where the one at its index starts now.
    fn start_of_insert(&self, op: &Value, track: Option<&str>) -> Option<f64> {
        let given = op["start"]
            .as_f64()
            .or_else(|| op["item"]["start"].as_f64());
        if given.is_some() {
            return given;
        }
        let tracks = &self.project?.tracks;
        let is_it = |found: &Arc<uncut_model::Track>| {
            Some(found.id.as_str()) == track && found.role == Some(TrackRole::Main)
        };
        let at = tracks.iter().position(is_it)?;
        let items = &tracks[at].items;
        let layout = Layout::new(tracks);
        let starts = layout.starts(at);
        let index = op["index"]
            .as_f64()
            .map_or(items.len(), |index| index as usize);
        let end = starts
            .last()
            .zip(items.last())
            .map(|(start, item)| start + item.duration);
        Some(starts.get(index).copied().or(end).unwrap_or_default())
    }
}

/// Its track and start stand in until the edit has landed.
fn new_item(id: Option<&str>, track: Option<&str>, start: Option<f64>) -> Option<CursorTarget> {
    match id {
        Some(id) => Some(CursorTarget {
            kind: CursorPlace::Item,
            item: Some(id.to_string()),
            at: Some(ItemPart::Centre),
            track: track.map(str::to_string),
            frame: start,
            ..CursorTarget::default()
        }),
        None => Some(time(start?, None)),
    }
}

fn time(frame: f64, end: Option<f64>) -> CursorTarget {
    CursorTarget {
        kind: CursorPlace::Time,
        frame: Some(frame),
        end: end.filter(|end| *end > frame),
        ..CursorTarget::default()
    }
}

fn over_the_picture(frame: f64, end: f64) -> CursorTarget {
    CursorTarget {
        preview: Some(true),
        ..time(frame, Some(end))
    }
}

fn range(range: &Value) -> Option<CursorTarget> {
    Some(time(range["start"].as_f64()?, range["end"].as_f64()))
}

fn frames(frames: &Value) -> Option<CursorTarget> {
    let frames = || list(frames).filter_map(Value::as_f64);
    let first = frames().reduce(f64::min)?;
    Some(over_the_picture(first, frames().reduce(f64::max)?))
}

fn words(input: &Value) -> CursorTarget {
    let range = &input["remove"][0];
    let from = word(&range["from"]);
    let owned = |value: &Value| text(value).map(str::to_string);
    CursorTarget {
        kind: CursorPlace::Words,
        media: owned(&input["media"]),
        item: owned(&input["item"]),
        from,
        to: from.and(word(&range["to"]).or(from)),
        ..CursorTarget::default()
    }
}

fn word(value: &Value) -> Option<f64> {
    let named = || {
        WORD.captures(value.as_str()?)?
            .get(1)?
            .as_str()
            .parse()
            .ok()
    };
    value.as_f64().or_else(named)
}

fn text(value: &Value) -> Option<&str> {
    value.as_str().filter(|text| !text.is_empty())
}

fn list(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}
