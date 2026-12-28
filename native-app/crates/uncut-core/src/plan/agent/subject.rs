use std::sync::Arc;

use serde_json::{Value, json};
use uncut_model::{
    Id, Item, ItemType, JsonField, MediaKind, ModuleUse, Object, Op, Project, TrackKind,
};

use super::placement::fresh_id;
use super::{at_op, check_fields, project_after};
use crate::arrange::taken_ids;
use crate::clip_box::Rect;
use crate::plan::desk::{Desk, Spot};
use crate::plan::{Look, Plan, Planned, TrackAsk};
use crate::vision::{check_can_be_seen, seconds_seen};

const BEHIND: &str = "text_behind_subject";
const REFRAME: &str = "reframe";
const SPLIT: &str = "split_at_shots";
const SYNC: &str = "sync_by_sound";
const SUBJECT_OPS: [&str; 5] = [BEHIND, REFRAME, SPLIT, "track", SYNC];
const CUTOUT: &str = "effect.cutout";
const NO_CLIP: &str = "There's no video clip under that text to put it behind.";
/// How often it is looked whether anybody is in a clip.
const LOOKS: u32 = 8;

/// Plans an op that depends on what is seen or heard in the footage.
pub type PlanLook<'a> = dyn FnMut(&Desk, &Look) -> Result<Vec<Op>, String> + 'a;

/// Plain ops for each `text_behind_subject`, `reframe`, `split_at_shots`, `track` and
/// `sync_by_sound`, planned on the project as the ops before it leave it. `prepare` writes the
/// others out first, and `look` plans what depends on what is seen or heard in the footage.
pub fn expand_subjects(
    project: &Arc<Project>,
    ops: &[Value],
    prepare: impl Fn(&[Value]) -> Result<Vec<Value>, String>,
    look: &mut PlanLook<'_>,
) -> Result<Vec<Value>, String> {
    let mut expanded = Vec::with_capacity(ops.len());
    for (index, raw) in ops.iter().enumerate() {
        let name = raw.get("op").and_then(Value::as_str).unwrap_or_default();
        let op = raw.as_object().filter(|_| SUBJECT_OPS.contains(&name));
        let Some(op) = op else {
            expanded.push(raw.clone());
            continue;
        };
        let mut plan = || {
            let asked = Asked::of(name, op)?;
            let before = prepare(&expanded).map_err(|why| {
                format!("the ops before it can't be applied: {why} Fix them, or send this op in its own call.")
            })?;
            let desk = Desk::new(project_after(project, &before));
            match asked {
                Asked::Behind(texts) => put_behind(&desk, &texts),
                Asked::Look(asked) => {
                    let ops = look(&desk, &asked)?;
                    Ok(ops.iter().map(JsonField::to_value).collect())
                }
            }
        };
        expanded.extend(plan().map_err(|why| at_op(index, name, why))?);
    }
    Ok(expanded)
}

enum Asked<'a> {
    Behind(Vec<&'a str>),
    Look(Look),
}

impl<'a> Asked<'a> {
    fn of(name: &str, op: &'a Object) -> Result<Self, String> {
        match name {
            BEHIND => {
                check_fields(op, &["op", "texts"])?;
                let texts = op.get("texts").and_then(Value::as_array);
                let texts = texts.filter(|texts| !texts.is_empty());
                let texts = texts.and_then(|texts| texts.iter().map(Value::as_str).collect());
                Ok(Self::Behind(texts.ok_or("texts must be text item ids.")?))
            }
            REFRAME => {
                check_fields(op, &["op", "item", "zoom"])?;
                let zoom = op.get("zoom").map(Value::as_f64);
                let zoom = zoom.map(|zoom| zoom.filter(|zoom| (1.0..=4.0).contains(zoom)));
                Ok(Self::Look(Look::Reframe {
                    item: text_of(op, "item").ok_or("item must be a clip id.")?,
                    zoom: zoom
                        .map(|zoom| zoom.ok_or("zoom must be a number from 1 to 4."))
                        .transpose()?,
                }))
            }
            SPLIT => {
                check_fields(op, &["op", "items"])?;
                let items = op.get("items").and_then(Value::as_array);
                let items = items.filter(|items| !items.is_empty());
                let ids = items.and_then(|items| {
                    let ids = items.iter().map(|id| id.as_str().map(str::to_owned));
                    ids.collect::<Option<Vec<Id>>>()
                });
                let ids = ids.ok_or("items must be clip ids.")?;
                Ok(Self::Look(Look::SplitAtShots(ids)))
            }
            SYNC => {
                check_fields(op, &["op", "items", "sound"])?;
                let items = op.get("items").and_then(Value::as_array);
                let items = items.and_then(|items| {
                    let ids = items.iter().map(|id| Some(id.as_str()?.to_owned()));
                    ids.collect::<Option<Vec<_>>>()
                });
                let sound = op.contains_key("sound").then(|| text_of(op, "sound"));
                Ok(Self::Look(Look::LineUp {
                    items: items.ok_or("items must be the ids of clips or sounds.")?,
                    sound: sound
                        .map(|sound| sound.ok_or("sound must be one of the items."))
                        .transpose()?,
                }))
            }
            _ => track_of(op).map(|ask| Self::Look(Look::Track(ask))),
        }
    }
}

fn text_of(op: &Object, key: &str) -> Option<String> {
    Some(op.get(key)?.as_str()?.to_owned())
}

fn track_of(op: &Object) -> Result<TrackAsk, String> {
    check_fields(op, &["op", "item", "target", "box", "at", "scale"])?;
    let area = op.get("box").and_then(Value::as_object).and_then(|area| {
        let side = |key: &str| area.get(key)?.as_f64().filter(|side| side.is_finite());
        Some(Rect {
            x: side("x")?,
            y: side("y")?,
            w: side("w")?,
            h: side("h")?,
        })
    });
    let at = op.get("at").and_then(Value::as_f64);
    let scales = op.get("scale").map_or(Some(false), Value::as_bool);
    Ok(TrackAsk {
        item: text_of(op, "item").ok_or("item must be the id of a text, sticker or image.")?,
        target: text_of(op, "target").ok_or("target must be a video clip's id.")?,
        area: area
            .ok_or("box must be {x, y, w, h} in canvas px, round the object at the frame at.")?,
        frame: at
            .filter(|at| at.fract() == 0.0)
            .ok_or("at must be a timeline frame.")?,
        scales: scales.ok_or("scale must be true or false.")?,
    })
}

impl Desk {
    /// The texts come to stand behind whoever is in the clip beneath them.
    pub fn put_texts_behind(&self, texts: &[Id]) -> Planned {
        let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
        let ops = put_behind(self, &texts)?.into_iter().map(Op::from_value);
        let ops = ops.collect::<Result<_, _>>();
        let ops = ops.map_err(|_| "The text couldn't be put behind the subject.")?;
        Ok(Plan::new(ops, "Put the text behind the subject"))
    }

    /// The footage under the texts and the seconds of it at which to look for people.
    pub(in crate::plan) fn seconds_behind(&self, texts: &[Id]) -> Result<(Id, Vec<f64>), String> {
        let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
        let under = under_texts(self, &texts)?;
        let (clip, (from, to)) = (&under.clip, under.shared);
        let second = |index: u32| {
            let part = (f64::from(index) + 0.5) / f64::from(LOOKS);
            let frame = (from + (to - from) * part).floor();
            seconds_seen(self.project(), clip.item, frame - clip.start)
        };
        let media = clip.item.media.clone().ok_or(NO_CLIP)?;
        Ok((media, (0..LOOKS).map(second).collect()))
    }
}

struct UnderTexts<'a> {
    clip: Spot<'a>,
    /// The frames in which both show.
    shared: (f64, f64),
    /// The lane that the clip takes over the texts.
    top: usize,
}

/// The clip that shows longest under the texts, unless they are behind its person already.
fn under_texts<'a>(desk: &'a Desk, texts: &[&str]) -> Result<UnderTexts<'a>, String> {
    let texts = texts.iter().map(|id| {
        desk.find(id)
            .filter(|spot| spot.item.item_type == ItemType::Text)
    });
    let texts: Option<Vec<_>> = texts.collect();
    let texts = texts.ok_or("Text behind subject works on text items: pick one or more texts.")?;
    let end_of = |spot: &Spot| spot.start + spot.item.duration;
    let from = texts
        .iter()
        .map(|text| text.start)
        .fold(f64::INFINITY, f64::min);
    let to = texts.iter().map(end_of).fold(f64::NEG_INFINITY, f64::max);
    let top = texts.iter().map(|text| text.lane).min().unwrap_or_default();
    let lowest = texts.iter().map(|text| text.lane).max().unwrap_or_default();

    let project = desk.project();
    let kind_of = |item: &Item| {
        let media = item.media.as_ref()?;
        let media = project.media.iter().find(|one| one.id == *media)?;
        Some(media.kind)
    };
    let mut best: Option<(Spot, f64)> = None;
    for spot in desk.spots() {
        let is_below = spot.lane > lowest
            && spot.track.kind == TrackKind::Video
            && spot.track.hidden != Some(true);
        if !is_below
            || kind_of(spot.item) != Some(MediaKind::Video)
            || spot.item.item_type != ItemType::Clip
        {
            continue;
        }
        let overlap = to.min(end_of(&spot)) - from.max(spot.start);
        if overlap > best.as_ref().map_or(0.0, |(_, most)| *most) {
            best = Some((spot, overlap));
        }
    }
    let (clip, _) = best.ok_or(NO_CLIP)?;
    check_can_be_seen(project, clip.item, "Background removal")?;
    if desk
        .spots()
        .any(|spot| spot.lane < top && is_cut_out_of(&spot, &clip))
    {
        return Err("That text is behind the person already.".to_owned());
    }
    let shared = (from.max(clip.start), to.min(end_of(&clip)));
    Ok(UnderTexts { clip, shared, top })
}

/// The clip under the texts comes once more above them, without its background and without sound.
fn put_behind(desk: &Desk, texts: &[&str]) -> Result<Vec<Value>, String> {
    let project = desk.project();
    let UnderTexts { clip, top, .. } = under_texts(desk, texts)?;
    let mut taken = taken_ids(project);
    let track = fresh_id("cutout", &taken);
    taken.insert(track.clone());
    let copy = fresh_id(&format!("{}-cutout", clip.item.id), &taken);
    let copy = cut_out(&clip, copy);
    let name = free_name(project, "Cutout");
    Ok(vec![
        json!({
            "op": "add_track",
            "index": top,
            "track": { "id": track, "kind": "video", "name": name },
        }),
        json!({ "op": "insert_item", "track": track, "item": copy.to_value() }),
    ])
}

fn is_cut_out_of(spot: &Spot, clip: &Spot) -> bool {
    let effects = spot.item.effects.as_deref().unwrap_or_default();
    spot.start == clip.start
        && spot.item.media == clip.item.media
        && effects.iter().any(|effect| effect.module == CUTOUT)
}

fn cut_out(clip: &Spot, id: Id) -> Item {
    let mut effects = clip.item.effects.clone().unwrap_or_default();
    effects.retain(|effect| effect.module != CUTOUT);
    let params = json!({ "mode": "person", "softness": 1, "shrink": 0 });
    let mut cutout = ModuleUse::new(CUTOUT.to_owned());
    cutout.params = params.as_object().cloned();
    effects.push(cutout);
    Item {
        id,
        start: Some(clip.start),
        mute: Some(true),
        effects: Some(effects),
        gap: None,
        linked_to: None,
        link: None,
        transition_in: None,
        ..Item::clone(clip.item)
    }
}

fn free_name(project: &Project, base: &str) -> String {
    let is_free = |name: &String| project.tracks.iter().all(|track| track.name != *name);
    let numbered = (2_u64..).map(|number| format!("{base} {number}"));
    let mut names = std::iter::once(base.to_owned()).chain(numbered);
    names.find(is_free).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_goes_behind_the_person_once() {
        let project = json!({
            "format": "uncut/0", "name": "Behind",
            "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "media": [{ "id": "m", "kind": "video", "name": "Talk", "path": "m.mp4",
                "probe": { "frames": 90, "width": 1920, "height": 1080 } }],
            "tracks": [
                { "id": "over", "kind": "text", "name": "Text", "items": [
                    { "id": "t", "type": "text", "text": "Hi", "start": 5, "duration": 20 },
                ] },
                { "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [
                    { "id": "c", "type": "clip", "media": "m", "duration": 90 },
                ] },
            ],
        });
        let desk = Desk::new(Arc::new(Project::from_value(project).unwrap()));
        let texts = ["t".to_owned()];
        let plan = desk.put_texts_behind(&texts).unwrap();
        let after = Desk::new(desk.draft(&plan.ops).unwrap());
        let tracks = &after.project().tracks;
        assert_eq!(tracks.len(), 3);
        let copy = &tracks[0].items[0];
        assert_eq!((copy.duration, copy.mute), (90.0, Some(true)));
        assert_eq!(copy.effects.as_ref().unwrap()[0].module, CUTOUT);
        let again = after.put_texts_behind(&texts).err();
        assert_eq!(
            again.as_deref(),
            Some("That text is behind the person already.")
        );
    }
}
