use std::ops::{Range, RangeInclusive};
use std::sync::Arc;

use uncut_model::{Frame, Id, Item, ItemType, NestItems, UnnestItem, sequence_length};

use super::desk::{Desk, Spot};
use super::labels::item_name;
use super::{Plan, Planned};
use crate::arrange::{taken_ids, unique_id};

impl Desk {
    /// Puts neighbouring main items into a sequence of their own, with what is linked to them.
    pub fn nest(&self, items: &[Id]) -> Planned {
        let named = self.find_all(items);
        let mates = items.iter().flat_map(|id| self.mates(id));
        let mates: Vec<_> = mates.map(|mate| mate.item.id.clone()).collect();
        let mut spots = self.find_all(&[items, &mates[..]].concat());
        spots.retain(Spot::is_main);
        spots.sort_by_key(|spot| spot.index);
        let (Some(first), Some(last)) = (spots.first(), spots.last()) else {
            return Err("Select clips on V1 to nest them.".to_owned());
        };
        if last.index - first.index + 1 != spots.len() {
            return Err("Clips nest together when none is left out between them.".to_owned());
        }
        let run = first.index..=last.index;
        let is_led = |spot: &Spot| {
            let mut mates = self.mates(&spot.item.id);
            mates.any(|mate| mate.is_main() && run.contains(&mate.index))
        };
        if let Some(free) = named.iter().find(|spot| !spot.is_main() && !is_led(spot)) {
            let name = item_name(self.project(), free.item);
            return Err(match free.item.item_type {
                ItemType::Captions => {
                    "Select the clips without the captions to nest them. The captions stay above the sequence and still follow its words.".to_owned()
                }
                ItemType::Clip | ItemType::Audio => format!(
                    "Select the clips without {name} to nest them, or link it to one of them first, so that it goes along."
                ),
                _ => format!(
                    "Select the clips without {name} to nest them. It stays above the sequence."
                ),
            });
        }
        for spot in &spots {
            spot.check_unlocked()?;
            for mate in self.mates(&spot.item.id) {
                self.check_goes_along(&mate, &run, first.start..last.end())?;
            }
        }
        let after = self.project().tracks[last.lane].items.get(last.index + 1);
        let is_joined =
            |item: Option<&Arc<Item>>| item.is_some_and(|it| it.transition_in.is_some());
        if is_joined(Some(first.item)) || is_joined(after) {
            return Err(
                "A transition joins these clips to the ones beside them. Take it away first, or nest those too."
                    .to_owned(),
            );
        }
        let items = spots.iter().map(|spot| spot.item.id.clone()).collect();
        let mut taken = taken_ids(self.project());
        let owners = taken.iter().filter_map(|id| id.split_once("-sequence"));
        let owners: Vec<_> = owners.map(|(owner, _)| owner.to_owned()).collect();
        taken.extend(owners);
        let item = unique_id("nested", &mut taken);
        let op = NestItems {
            name: Some("Sequence".to_owned()),
            ..NestItems::new(items, format!("{item}-sequence"), item)
        };
        let ops = vec![op.into()];
        self.draft(&ops)?;
        Ok(Plan::new(ops, "Nest into a sequence"))
    }

    fn check_goes_along(
        &self,
        mate: &Spot,
        run: &RangeInclusive<usize>,
        played: Range<Frame>,
    ) -> Result<(), String> {
        mate.check_unlocked()?;
        let name = item_name(self.project(), mate.item);
        if mate.is_main() {
            return match run.contains(&mate.index) {
                true => Ok(()),
                false => Err(format!(
                    "{name} is linked to one of these clips. Nest it too, or unlink it."
                )),
            };
        }
        if mate.start < played.start || mate.end() > played.end {
            return Err(format!(
                "The linked {name} plays on beyond these clips. Trim it or unlink it to nest them."
            ));
        }
        Ok(())
    }

    pub fn unnest(&self, item: &str) -> Planned {
        let spot = self.find(item);
        let spot = spot.filter(|spot| spot.item.item_type == ItemType::Sequence);
        let spot = spot.ok_or("Select a sequence item to unnest it.")?;
        if !self.can_unnest(&spot) {
            return Err(
                "Only a sequence that plays whole and is used once can be unnested.".to_owned(),
            );
        }
        let op = UnnestItem::new(item.to_owned());
        Ok(Plan::new(vec![op.into()], "Unnest"))
    }

    /// Whether nothing but the sequence itself would be lost.
    fn can_unnest(&self, spot: &Spot) -> bool {
        let project = self.project();
        let id = spot.item.sequence.as_deref();
        let Some(sequence) = id.and_then(|id| project.sequence(id)) else {
            return false;
        };
        let nested = project.sequences.iter().flatten();
        let nested = nested.flat_map(|sequence| &sequence.tracks);
        let tracks = project.tracks.iter().chain(nested);
        let items = tracks.flat_map(|track| &track.items);
        let uses = items.filter(|item| item.sequence.as_deref() == id).count();
        uses == 1
            && spot.item.in_frame.unwrap_or(0.0) == 0.0
            && spot.item.duration == sequence_length(sequence)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use uncut_model::{JsonField as _, Project};

    use super::*;
    use crate::flatten_sequences;

    /// Clips a, b and c of 100 frames with their sounds, which duck the music.
    fn film() -> Desk {
        let clip = |id: &str| json!({ "id": id, "type": "clip", "media": "m", "in": 0, "duration": 100, "link": format!("l-{id}") });
        let sound = |id: &str, start: i64| {
            json!({ "id": format!("s-{id}"), "type": "audio", "media": "m", "in": 0,
                "start": start, "duration": 100, "link": format!("l-{id}") })
        };
        let duck = json!({ "module": "audio.duck", "params": { "under": ["voice"] } });
        let project = json!({
            "format": "uncut/0", "name": "Film",
            "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "media": [{ "id": "m", "kind": "video", "name": "m", "path": "m.mp4", "probe": { "frames": 900, "hasAudio": true } }],
            "tracks": [
                { "id": "main", "kind": "video", "role": "main", "name": "Main",
                  "items": [clip("a"), clip("b"), clip("c")] },
                { "id": "voice", "kind": "audio", "name": "Voice", "mixer": { "gainDb": -3 },
                  "items": [sound("a", 0), sound("c", 200), sound("b", 100)] },
                { "id": "music", "kind": "audio", "name": "Music", "mixer": { "effects": [duck] },
                  "items": [{ "id": "song", "type": "audio", "media": "m", "start": 0, "duration": 300 }] },
            ],
        });
        Desk::new(Arc::new(Project::from_value(project).unwrap()))
    }

    fn after(desk: &Desk, plan: &Plan) -> Desk {
        Desk::new(desk.draft(&plan.ops).unwrap())
    }

    /// Every item by its place: what it plays, not what it is called.
    fn played(project: &Arc<Project>) -> Vec<Value> {
        let flat = Desk::new(flatten_sequences(project).unwrap());
        let shown = flat.spots().map(|spot| {
            json!([
                spot.start,
                spot.track.id,
                spot.item.duration,
                spot.item.in_frame,
                spot.item.item_type.as_str()
            ])
        });
        let mut shown: Vec<_> = shown.collect();
        shown.sort_by_key(Value::to_string);
        shown
    }

    #[test]
    fn clips_nest_with_their_sounds_and_come_back_with_them() {
        let film = film();
        let both = ["s-b", "b", "c"].map(str::to_owned);
        let nested = after(&film, &film.nest(&both).unwrap());
        let ids: Vec<_> = nested.spots().map(|spot| spot.item.id.clone()).collect();
        assert_eq!(ids, ["a", "nested-1", "s-a", "song"]);
        assert_eq!(played(nested.project()), played(film.project()));
        let back = after(&nested, &nested.unnest("nested-1").unwrap());
        assert!(back.project().sequences.is_none());
        assert_eq!(back.project().tracks.len(), 3);
        assert_eq!(played(back.project()), played(film.project()));
    }

    #[test]
    fn clips_nest_again_after_a_nested_block_was_deleted() {
        let film = film();
        let nested = after(&film, &film.nest(&["b".to_owned()]).unwrap());
        let deleted = after(&nested, &nested.delete(&["nested-1".to_owned()]).unwrap());
        let again = after(&deleted, &deleted.nest(&["c".to_owned()]).unwrap());
        assert!(again.find("nested-2").is_some());
        let problems = uncut_model::validate_project(
            &again.project().to_value(),
            &uncut_model::Modules::default(),
        );
        let is_used_twice = |problem: &uncut_model::Problem| problem.code == "duplicate-id";
        assert!(!problems.iter().any(is_used_twice), "{problems:?}");
    }

    #[test]
    fn it_is_said_why_clips_do_not_nest() {
        let film = film();
        let refused = |items: &[&str]| {
            let items: Vec<_> = items.iter().map(|id| (*id).to_owned()).collect();
            film.nest(&items).unwrap_err()
        };
        assert_eq!(refused(&["song"]), "Select clips on V1 to nest them.");
        assert!(refused(&["a", "c"]).contains("none is left out between them"));
        assert!(
            refused(&["a", "song"]).starts_with("Select the clips without m to nest them, or link")
        );
        let long = json!([{ "op": "update_item", "item": "s-a", "set": { "duration": 110 } }]);
        let long = Vec::from_value(long).unwrap();
        let apart = Desk::new(crate::edit::apply_unchecked(film.project(), &long).unwrap());
        let why = apart.nest(&["a".to_owned()]).unwrap_err();
        assert!(why.contains("plays on beyond these clips"), "{why}");
    }
}
