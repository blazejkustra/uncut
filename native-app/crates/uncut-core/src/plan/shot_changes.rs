//! Shots inside one video: where a clip goes on with another one, and cutting it there.

use std::collections::{HashMap, HashSet};

use uncut_model::{Frame, Id, Item, ItemType, Op, Project, SplitItem};

use super::desk::{Desk, Spot};
use super::{GONE, Plan, Planned, item_name};
use crate::arrange::{taken_ids, unique_id, without_number};
use crate::vision::{FRAME_EPSILON, check_can_be_seen, seconds_seen};

/// The seconds of a video at which another shot starts.
pub type ShotStarts = Vec<f64>;

const NO_CHANGES: &str = "There are no shot changes in this clip, so there's nothing to split.";
const NO_CHANGES_IN_ANY: &str =
    "There are no shot changes in these clips, so there's nothing to split.";

/// Which shot of a video shows at a second of it.
pub(super) fn shot_at(starts: &[f64], seconds: f64) -> usize {
    starts.partition_point(|start| *start <= seconds + FRAME_EPSILON)
}

/// The frames of a clip at which its video goes on with another shot.
fn changes_in(project: &Project, item: &Item, starts: &[f64]) -> Vec<Frame> {
    let shot = |frame: usize| shot_at(starts, seconds_seen(project, item, frame as f64));
    let mut last = shot(0);
    let frames = 1..item.duration as usize;
    let changes = frames.filter(|frame| std::mem::replace(&mut last, shot(*frame)) != last);
    changes.map(|frame| frame as Frame).collect()
}

/// A clip in pieces: the ops that cut it, and the ids of its pieces in their order.
pub(super) struct Pieces {
    pub ops: Vec<Op>,
    pub ids: Vec<Id>,
}

/// Cuts an item at these frames of it, which rise. The last cut is made first, so that the in
/// point of each piece is counted from the start of the whole.
pub(super) fn cut_into(item: &str, cuts: &[Frame], taken: &mut HashSet<Id>) -> Pieces {
    let new_ids = cuts.iter().map(|_| unique_id(without_number(item), taken));
    let new_ids: Vec<_> = new_ids.collect();
    let splits = cuts.iter().zip(&new_ids).rev();
    let splits = splits.map(|(cut, id)| SplitItem::new(item.to_owned(), *cut, id.clone()).into());
    Pieces {
        ops: splits.collect(),
        ids: [item.to_owned()].into_iter().chain(new_ids).collect(),
    }
}

impl Desk {
    /// Where a clip goes on with another shot of its video and can be cut. The error says why it
    /// can't be cut at any of them.
    pub(super) fn shot_changes(&self, spot: &Spot, starts: &[f64]) -> Result<Vec<Frame>, String> {
        let changes = changes_in(self.project(), spot.item, starts);
        let mut why = None;
        let mut cuts = Vec::with_capacity(changes.len());
        for change in &changes {
            match self.check_cut(spot, spot.start + change, "", false) {
                Ok(()) => cuts.push(*change),
                Err(problem) => why = Some(problem.trim_end().to_owned()),
            }
        }
        match why.filter(|_| cuts.is_empty()) {
            Some(why) => Err(why),
            None => Ok(cuts),
        }
    }

    /// The clips among these items to split at the shot changes of their videos.
    pub(super) fn clips_with_shots(&self, items: &[Id]) -> Result<Vec<Spot<'_>>, String> {
        let spots: Vec<Spot> = items.iter().filter_map(|id| self.find(id)).collect();
        let is_picture = |spot: &&Spot| spot.item.item_type == ItemType::Clip;
        let pictures: Vec<Spot> = spots.iter().filter(is_picture).cloned().collect();
        let clips = self.without_followers(if pictures.is_empty() { spots } else { pictures });
        if clips.is_empty() {
            return Err(GONE.to_owned());
        }
        for clip in &clips {
            clip.check_unlocked()?;
            check_can_be_seen(self.project(), clip.item, "Split at shot changes")?;
        }
        Ok(clips)
    }

    /// Cuts clips wherever their videos go on with another shot.
    pub fn split_at_shots(&self, items: &[Id], starts: &HashMap<Id, ShotStarts>) -> Planned {
        let clips = self.clips_with_shots(items)?;
        let mut taken = taken_ids(self.project());
        let (mut ops, mut problem) = (Vec::new(), None);
        for clip in &clips {
            let media = clip.item.media.as_ref();
            let starts = media.and_then(|media| starts.get(media));
            let starts = starts.map_or(&[][..], Vec::as_slice);
            match self.shot_changes(clip, starts) {
                Ok(cuts) => ops.extend(cut_into(&clip.item.id, &cuts, &mut taken).ops),
                Err(why) => problem = Some(why),
            }
        }
        let what = match clips[..] {
            [only] => item_name(self.project(), only.item),
            _ => format!("{} clips", clips.len()),
        };
        let summary = match ops.len() {
            0 if problem.is_some() => return Err(problem.unwrap_or_default()),
            0 if clips.len() == 1 => return Err(NO_CHANGES.to_owned()),
            0 => return Err(NO_CHANGES_IN_ANY.to_owned()),
            1 => format!("Split {what} at 1 shot change"),
            count => format!("Split {what} at {count} shot changes"),
        };
        Ok(Plan::new(ops, summary))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::json;
    use uncut_model::JsonField as _;

    use super::*;

    fn desk(duration: f64) -> Desk {
        let project = json!({
            "format": "uncut/0", "name": "Shots",
            "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "media": [{ "id": "m", "kind": "video", "name": "Film", "path": "m.mp4",
                "probe": { "frames": 600, "width": 1920, "height": 1080, "hasAudio": true } }],
            "tracks": [
                { "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [
                    { "id": "c", "type": "clip", "media": "m", "in": 30, "duration": duration,
                      "link": "l", "mute": true },
                ] },
                { "id": "a", "kind": "audio", "name": "Sound", "items": [
                    { "id": "s", "type": "audio", "media": "m", "in": 30, "start": 0,
                      "duration": duration, "link": "l" },
                ] },
            ],
        });
        Desk::new(Arc::new(Project::from_value(project).unwrap()))
    }

    #[test]
    fn a_clip_and_its_linked_sound_are_split_where_the_next_shot_begins() {
        let desk = desk(300.0);
        let starts = HashMap::from([("m".to_owned(), vec![0.5, 3.3333, 7.0, 19.0])]);
        let picked = ["c".to_owned(), "s".to_owned()];
        let plan = desk.split_at_shots(&picked, &starts).unwrap();
        assert_eq!(plan.summary, "Split Film at 2 shot changes");
        let after = desk.draft(&plan.ops).unwrap();
        for track in &after.tracks {
            let items = track.items.iter();
            let parts: Vec<_> = items
                .map(|it| (it.in_frame.unwrap(), it.duration))
                .collect();
            assert_eq!(parts, [(30.0, 70.0), (100.0, 110.0), (210.0, 120.0)]);
        }
        let none = desk.split_at_shots(&picked, &HashMap::new()).unwrap_err();
        assert_eq!(none, NO_CHANGES);
        let sound = desk.split_at_shots(&picked[1..], &starts).unwrap_err();
        assert_eq!(sound, "Split at shot changes works on video clips.");
    }
}
