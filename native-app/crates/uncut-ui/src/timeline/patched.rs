//! The project while a value is dragged: the edit is applied here, unchecked, for the picture and
//! the panels. The service layer makes the real one when the drag ends.

use std::sync::Arc;

use uncut_model::{Item, JsonField, Object, Op, Project, Track};

fn merged<T: JsonField>(now: &T, set: &Object) -> Option<T> {
    let mut value = now.to_value();
    let fields = value.as_object_mut()?;
    for (key, value) in set {
        match value.is_null() {
            true => drop(fields.shift_remove(key)),
            false => drop(fields.insert(key.clone(), value.clone())),
        }
    }
    T::from_value(value).ok()
}

fn change_item(project: &mut Project, id: &str, set: &Object) -> Option<()> {
    let holds = |track: &&mut Arc<Track>| track.items.iter().any(|item| item.id == id);
    let track = Arc::make_mut(project.tracks.iter_mut().find(holds)?);
    let item = track.items.iter_mut().find(|item| item.id == id)?;
    *item = Arc::new(merged::<Item>(item, set)?);
    Some(())
}

fn change_track(project: &mut Project, id: &str, set: &Object) -> Option<()> {
    let track = project.tracks.iter_mut().find(|track| track.id == id)?;
    let mut bare = (**track).clone();
    let items = std::mem::take(&mut bare.items);
    let mut changed = merged(&bare, set)?;
    changed.items = items;
    *track = Arc::new(changed);
    Some(())
}

fn change_project(project: &mut Project, set: &Object) -> Option<()> {
    for (key, value) in set {
        let value = value.clone();
        match key.as_str() {
            "canvas" => project.canvas = JsonField::from_value(value).ok()?,
            "master" => project.master = JsonField::from_value(value).ok(),
            "motionBlur" => project.motion_blur = JsonField::from_value(value).ok(),
            _ => {}
        }
    }
    Some(())
}

/// None when an op does more than change values.
pub fn patched(project: &Arc<Project>, ops: &[Op]) -> Option<Arc<Project>> {
    let mut project = (**project).clone();
    for op in ops {
        match op {
            Op::UpdateItem(op) => change_item(&mut project, &op.item, &op.set)?,
            Op::UpdateTrack(op) => change_track(&mut project, &op.track, &op.set)?,
            Op::UpdateProject(op) => change_project(&mut project, &op.set)?,
            Op::SetTransition(op) => {
                let set = Object::from_iter([("transitionIn".to_string(), op.transition.clone())]);
                change_item(&mut project, &op.item, &set)?;
            }
            _ => return None,
        }
    }
    Some(Arc::new(project))
}

#[cfg(test)]
mod tests {
    use super::super::board::tests::sample;
    use super::super::plan::{Switch, flip};
    use super::*;
    use serde_json::Value as Json;
    use uncut_model::{DeleteTrack, UpdateItem};

    #[test]
    fn only_what_changes_is_another_item() {
        let board = sample();
        let clips = &board.lanes[board.main().unwrap()].clips;
        let set = Object::from_iter([("fadeIn".to_string(), Json::from(9))]);
        let op = UpdateItem::new(clips[0].id().to_string(), set).into();
        let after = patched(&board.project, &[op]).unwrap();
        let main = after.tracks.iter().find(|track| track.is_main()).unwrap();
        assert_eq!(main.items[0].fade_in, Some(9.0));
        assert!(Arc::ptr_eq(&main.items[1], &clips[1].item));
    }

    #[test]
    fn a_track_keeps_its_items() {
        let board = sample();
        let track = &board.lanes.last().unwrap().track;
        let after = patched(&board.project, &flip(track, Switch::Mute).ops).unwrap();
        let after = after.tracks.iter().find(|it| it.id == track.id).unwrap();
        assert_eq!(after.items.len(), track.items.len());
        assert_eq!(after.mixer.as_ref().unwrap().mute, Some(true));
    }

    #[test]
    fn a_deleted_track_waits_for_the_service() {
        let board = sample();
        let op = DeleteTrack::new("music".to_string()).into();
        assert!(patched(&board.project, &[op]).is_none());
    }
}
