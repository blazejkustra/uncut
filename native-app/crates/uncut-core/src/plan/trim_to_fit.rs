use uncut_model::{Edge, Frame, Op};

use super::desk::{Desk, Spot};
use super::transitions::transition_info;
use super::{Plan, Planned, transition_name};

/// What goes off the two clips at a cut, in frames of the timeline.
#[derive(Clone, Copy)]
struct Trims {
    end_of_previous: Frame,
    start: Frame,
}

impl Desk {
    /// Trims the clips at a cut just enough that a transition has footage to overlap them with, and
    /// puts it there. It gets shorter only where the clips would.
    pub fn trim_to_fit(&self, item: &str, module: &str, wanted: Option<Frame>) -> Planned {
        let spot = self.cut_before(item)?;
        let previous = spot.previous().ok_or("Nothing is before this cut.")?;
        let info = transition_info(module).ok_or("This transition can't be trimmed for.")?;
        let wanted = wanted.unwrap_or_else(|| info.default_frames(self.fps()));
        let most = wanted.round().clamp(info.least_frames, info.most_frames);
        let mut lengths = (info.least_frames as u32..=most as u32)
            .rev()
            .map(f64::from);
        let length = lengths.find(|length| self.has_room_after(&spot, *length));
        let length = length.ok_or("The clips at this cut are too short to trim.")?;

        let trims = self.trims_for(&spot, length);
        let mut ops: Vec<Op> = Vec::new();
        let edges = [
            (previous.id.as_str(), Edge::End, -trims.end_of_previous),
            (item, Edge::Start, trims.start),
        ];
        for (id, edge, by) in edges.into_iter().filter(|(_, _, by)| *by != 0.0) {
            let trim = Self::new(self.draft(&ops)?).trim(id, edge, by, None)?;
            ops.extend(trim.plan.ops);
        }
        let put = Self::new(self.draft(&ops)?).set_transition(item, module, Some(length))?;
        ops.extend(put.ops);
        self.draft(&ops)?;
        let name = transition_name(module).to_lowercase();
        Ok(Plan::new(ops, format!("Trimmed to fit a {name}")))
    }

    fn trims_for(&self, spot: &Spot, length: Frame) -> Trims {
        let half = (length / 2.0).ceil();
        let trim = |spare: Frame, speed: Option<f64>| {
            let missing = f64::max(0.0, half - spare);
            (missing / speed.unwrap_or(1.0)).ceil()
        };
        let end_of_previous = spot.previous().map_or(0.0, |previous| {
            trim(self.spare_after(previous), previous.speed)
        });
        Trims {
            end_of_previous,
            start: trim(self.spare_before(spot.item), spot.item.speed),
        }
    }

    /// A transition takes at most half of each of its clips.
    fn has_room_after(&self, spot: &Spot, length: Frame) -> bool {
        let trims = self.trims_for(spot, length);
        let before = spot.previous().map_or(0.0, |previous| previous.duration);
        let shorter = f64::min(
            before - trims.end_of_previous,
            spot.item.duration - trims.start,
        );
        (shorter / 2.0).floor() >= length
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use uncut_model::{JsonField as _, Project};

    use super::*;

    fn desk(items: Value) -> Desk {
        let project = json!({
            "format": "uncut/0", "name": "Film",
            "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "media": [{ "id": "m", "kind": "video", "name": "m.mp4", "path": "m.mp4",
                        "probe": { "frames": 100, "fps": 30 } }],
            "tracks": [{ "id": "main", "kind": "video", "role": "main", "name": "Main", "items": items }],
        });
        Desk::new(std::sync::Arc::new(Project::from_value(project).unwrap()))
    }

    fn clip(id: &str, from: u32, duration: u32) -> Value {
        json!({ "id": id, "type": "clip", "media": "m", "in": from, "duration": duration })
    }

    fn fitted(desk: &Desk) -> Vec<(Frame, Frame, Option<Frame>)> {
        let plan = desk
            .trim_to_fit("b", "transition.crossfade", Some(15.0))
            .unwrap();
        let after = Desk::new(desk.draft(&plan.ops).unwrap());
        let items = ["a", "b"].map(|id| after.find(id).unwrap().item.clone());
        let told = items.iter().map(|item| {
            let transition = item.transition_in.as_ref();
            (
                item.in_frame.unwrap(),
                item.duration,
                transition.map(|it| it.duration),
            )
        });
        told.collect()
    }

    #[test]
    fn both_clips_lose_half_the_transition_and_no_more() {
        let whole = desk(json!([clip("a", 0, 100), clip("b", 0, 100)]));
        assert_eq!(fitted(&whole), [(0.0, 92.0, None), (8.0, 92.0, Some(15.0))]);
        let spare = desk(json!([clip("a", 0, 97), clip("b", 20, 80)]));
        assert_eq!(
            fitted(&spare),
            [(0.0, 92.0, None), (20.0, 80.0, Some(15.0))]
        );
    }

    #[test]
    fn short_clips_get_a_shorter_one() {
        let short = desk(json!([clip("a", 76, 24), clip("b", 0, 24)]));
        assert_eq!(fitted(&short), [(76.0, 19.0, None), (5.0, 19.0, Some(9.0))]);
    }
}
