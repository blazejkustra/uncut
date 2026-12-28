//! The named markers and the scenes of the project.

use uncut_core::arrange::{taken_ids, unique_id};
use uncut_model::{JsonField as _, Marker, Object, Project, Scene, UpdateProject};

use super::super::board::Board;
use super::{Plan, Planned, set_project};

pub fn markers(project: &Project) -> &[Marker] {
    project.markers.as_deref().unwrap_or_default()
}

pub fn scenes(project: &Project) -> &[Scene] {
    project.scenes.as_deref().unwrap_or_default()
}

fn fields_of(markers: Option<Vec<Marker>>, scenes: Option<Vec<Scene>>) -> Object {
    let markers = markers.map(|it| ("markers".to_string(), it.to_value()));
    let scenes = scenes.map(|it| ("scenes".to_string(), it.to_value()));
    markers.into_iter().chain(scenes).collect()
}

fn with_markers(board: &Board, change: impl FnOnce(&mut Vec<Marker>), summary: String) -> Planned {
    let mut all = markers(&board.project).to_vec();
    change(&mut all);
    all.sort_by(|a, b| a.frame.total_cmp(&b.frame));
    let set = fields_of(Some(all), None);
    Ok(set_project(&board.project, set, summary))
}

fn with_scenes(board: &Board, change: impl FnOnce(&mut Vec<Scene>), summary: String) -> Planned {
    let mut all = scenes(&board.project).to_vec();
    change(&mut all);
    all.sort_by(|a, b| a.start.total_cmp(&b.start));
    let set = fields_of(None, Some(all));
    Ok(set_project(&board.project, set, summary))
}

fn labelled(frame: f64, name: &str) -> Marker {
    let name = name.trim();
    Marker {
        label: (!name.is_empty()).then(|| name.to_string()),
        ..Marker::new(frame)
    }
}

pub fn add_marker(board: &Board, frame: f64, name: &str) -> Planned {
    let marker = labelled(frame.round().clamp(0.0, board.end), name);
    if markers(&board.project).contains(&marker) {
        return Err("There is a marker here already.".to_string());
    }
    let summary = format!("Add marker {}", name.trim());
    let summary = summary.trim_end().to_string();
    with_markers(board, |all| all.push(marker), summary)
}

pub fn rename_marker(board: &Board, index: usize, name: &str) -> Planned {
    let change = |all: &mut Vec<Marker>| {
        if let Some(marker) = all.get_mut(index) {
            *marker = labelled(marker.frame, name);
        }
    };
    with_markers(board, change, "Rename marker".to_string())
}

pub fn move_marker(board: &Board, index: usize, frame: f64) -> Planned {
    let frame = frame.round().clamp(0.0, board.end);
    let change = |all: &mut Vec<Marker>| {
        if let Some(marker) = all.get_mut(index) {
            marker.frame = frame;
        }
    };
    with_markers(board, change, "Move marker".to_string())
}

pub fn remove_marker(board: &Board, index: usize) -> Planned {
    let change = |all: &mut Vec<Marker>| {
        if index < all.len() {
            all.remove(index);
        }
    };
    with_markers(board, change, "Remove marker".to_string())
}

pub fn add_scene(board: &Board, (start, end): (f64, f64), name: &str) -> Planned {
    let all = scenes(&board.project);
    if let Some(there) = all.iter().find(|it| it.start < end && start < it.end) {
        return Err(format!("{} is there already.", there.name));
    }
    let mut taken = taken_ids(&board.project);
    taken.extend(all.iter().map(|scene| scene.id.clone()));
    let id = unique_id("scene", &mut taken);
    let name = match name.trim() {
        "" => format!("Scene {}", all.len() + 1),
        name => name.to_string(),
    };
    let summary = format!("Add scene {name}");
    let scene = Scene::new(id, name, start, end);
    with_scenes(board, |all| all.push(scene), summary)
}

pub fn rename_scene(board: &Board, id: &str, name: &str) -> Planned {
    if name.trim().is_empty() {
        return Ok(Plan::default());
    }
    let change = |all: &mut Vec<Scene>| {
        if let Some(scene) = all.iter_mut().find(|scene| scene.id == id) {
            scene.name = name.trim().to_string();
        }
    };
    with_scenes(board, change, "Rename scene".to_string())
}

pub fn remove_scene(board: &Board, id: &str) -> Planned {
    let change = |all: &mut Vec<Scene>| all.retain(|scene| scene.id != id);
    with_scenes(board, change, "Remove scene".to_string())
}

fn within(project: &Project, end: f64) -> Object {
    let markers = markers(project).iter().filter(|it| it.frame <= end);
    let scenes = scenes(project).iter().filter(|scene| scene.start < end);
    let scenes = scenes.map(|scene| Scene {
        end: scene.end.min(end),
        ..scene.clone()
    });
    fields_of(Some(markers.cloned().collect()), Some(scenes.collect()))
}

impl Plan {
    /// Markers and scenes past the end go when the film gets shorter: without this the edit
    /// would be refused because of them.
    pub fn with_marks(mut self, board: &Board) -> Self {
        let project = &board.project;
        let has_none = markers(project).is_empty() && scenes(project).is_empty();
        if has_none {
            return self;
        }
        let Some(after) = self.made(board) else {
            return self;
        };
        let end = after.layout().duration;
        let is_past = |after: &Project| {
            let mut frames = markers(after).iter().map(|it| it.frame);
            frames.any(|frame| frame > end) || scenes(after).iter().any(|it| it.end > end)
        };
        if is_past(after.project()) {
            let kept = within(after.project(), end);
            self.ops.push(UpdateProject::new(kept).into());
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::board::tests::board;
    use super::super::{Reach, delete};
    use super::*;
    use serde_json::json;

    fn made(board: &Board, plan: Plan) -> Board {
        Board::new(&plan.made(board).expect("the edit can be made"))
    }

    #[test]
    fn a_shorter_film_keeps_the_marks_it_still_has() {
        let clip =
            |id: &str| json!({ "id": id, "type": "clip", "media": "m", "in": 0, "duration": 60 });
        let film = board(json!([
            { "id": "main", "kind": "video", "name": "Footage", "role": "main",
              "items": [clip("a"), clip("b")] },
        ]));
        let film = made(&film, add_marker(&film, 30.0, "Start").unwrap());
        let film = made(&film, add_marker(&film, 110.0, "Late").unwrap());
        let film = made(&film, add_scene(&film, (40.0, 100.0), "Middle").unwrap());
        let shorter = delete(&film, &["b".to_string()], Reach::Linked).unwrap();
        let film = made(&film, shorter.with_marks(&film));
        let labels: Vec<_> = markers(&film.project).iter().map(|it| it.frame).collect();
        assert_eq!(labels, [30.0]);
        assert_eq!(scenes(&film.project)[0].end, 60.0);
    }
}
