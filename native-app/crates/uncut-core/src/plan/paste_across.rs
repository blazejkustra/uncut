//! Paste into a project that the items don't come from.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;
use uncut_model::{
    AddMedia, Frame, Id, Item, JsonField as _, Media, Object, Op, Project, ProjectLut, TimedModule,
    UpdateProject,
};

use super::desk::Desk;
use super::labels::item_name;
use super::reshape::{TextRuler, fit_items};
use super::{Copied, Pasted, Plan, Planned};
use crate::arrange::{moved_keys, taken_ids, unique_id, without_number};
use crate::text::{has_shipped_fonts, name_shipped_font};

/// The project that items were copied from, as it was then.
#[derive(Clone, Debug)]
pub struct Origin {
    pub project: Arc<Project>,
    pub folder: PathBuf,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PastedAcross {
    pub pasted: Pasted,
    /// What the timeline there calls the items that this project can't take.
    pub left_out: Vec<String>,
}

impl Desk {
    /// Pastes what this project can take, with the media and the colour tables that it lacks. In a
    /// film of another shape the items are fitted as in a new format. `folder` is this project's own.
    pub fn paste_from(
        &self,
        origin: &Origin,
        copied: &[Copied],
        folder: &Path,
        frame: Frame,
        ruler: &mut dyn TextRuler,
    ) -> Planned<PastedAcross> {
        let mut carrier = Carrier::new(self, origin, folder);
        let carried = copied.iter().map(|copy| (copy, carrier.carry(copy)));
        let carried: Vec<_> = carried.collect();
        let with_all = Desk::new(self.draft(&carrier.ops(&carried))?);
        let fits = |copies: &[Copied]| {
            let pasted = with_all.paste(copies, frame);
            pasted.is_ok_and(|pasted| with_all.draft(&pasted.plan.ops).is_ok())
        };
        let whole: Vec<_> = carried.iter().filter_map(|(_, new)| new.clone()).collect();
        let is_whole = fits(&whole);
        let (kept, left): (Vec<_>, Vec<_>) = carried.into_iter().partition(|(_, new)| {
            let new = new.as_ref();
            new.is_some_and(|new| is_whole || fits(std::slice::from_ref(new)))
        });
        let names = left.iter().map(|(copy, _)| &copy.item);
        let left_out = names.map(|item| item_name(&origin.project, item)).collect();
        let mut ops = carrier.ops(&kept);
        let kept: Vec<_> = kept.into_iter().filter_map(|(_, new)| new).collect();
        if kept.is_empty() && !copied.is_empty() {
            return Ok(PastedAcross {
                pasted: Pasted {
                    plan: Plan::default(),
                    items: Vec::new(),
                },
                left_out,
            });
        }
        let with_kept = Desk::new(self.draft(&ops)?);
        let mut pasted = with_kept.paste(&kept, frame)?;
        let made = with_kept.draft(&pasted.plan.ops)?;
        ops.append(&mut pasted.plan.ops);
        ops.extend(fit_items(
            &made,
            &origin.project.canvas,
            &pasted.items,
            ruler,
        ));
        pasted.plan.ops = ops;
        Ok(PastedAcross { pasted, left_out })
    }
}

type Carried<'a> = (&'a Copied, Option<Copied>);

/// Rewrites items for their new project and remembers what they need there.
struct Carrier<'a> {
    project: &'a Project,
    origin: &'a Origin,
    folder: &'a Path,
    taken: HashSet<Id>,
    /// New ids for old ones.
    media: HashMap<Id, Id>,
    new_media: Vec<Media>,
    tables: HashMap<Id, Id>,
    new_tables: Vec<ProjectLut>,
}

impl<'a> Carrier<'a> {
    fn new(desk: &'a Desk, origin: &'a Origin, folder: &'a Path) -> Self {
        Self {
            project: desk.project(),
            origin,
            folder,
            taken: taken_ids(desk.project()),
            media: HashMap::new(),
            new_media: Vec::new(),
            tables: HashMap::new(),
            new_tables: Vec::new(),
        }
    }

    fn is_home(&self) -> bool {
        self.origin.folder == self.folder
    }

    /// None for what lives in the folder or the timeline of the other project alone.
    fn carry(&mut self, copy: &Copied) -> Option<Copied> {
        let old = &*copy.item;
        let is_bound = old.src.is_some() || old.sequence.is_some();
        if is_bound && !self.is_home() {
            return None;
        }
        let mut item = old.clone();
        if let Some(media) = &old.media {
            item.media = Some(self.media(media)?);
        }
        if let Some(props) = &mut item.props {
            self.rename_media_in(props)?;
        }
        for effect in item.effects.iter_mut().flatten() {
            if let Some(params) = &mut effect.params {
                self.rename_table_in(params);
            }
        }
        let from = self.origin.project.canvas.fps;
        let to = self.project.canvas.fps;
        let rate = to / from;
        if from != to {
            retime(&mut item, rate);
        }
        if has_shipped_fonts(&self.origin.project) {
            name_shipped_font(self.project, item.item_type, &mut item.style);
        }
        Some(Copied {
            item: Arc::new(item),
            offset: (copy.offset * rate).floor(),
            ..copy.clone()
        })
    }

    fn media(&mut self, old: &str) -> Option<Id> {
        if let Some(known) = self.media.get(old) {
            return Some(known.clone());
        }
        let mut theirs = self.origin.project.media.iter();
        let theirs = theirs.find(|media| media.id == old)?;
        let path = self.origin.folder.join(&theirs.path);
        let is_same = |ours: &&Arc<Media>| match self.is_home() {
            true => ours.id == old,
            false => self.folder.join(&ours.path) == path,
        };
        let ours = self.project.media.iter().find(is_same);
        let id = match ours {
            Some(ours) => ours.id.clone(),
            None => self.add_media(theirs, &path),
        };
        self.media.insert(old.to_owned(), id.clone());
        Some(id)
    }

    fn add_media(&mut self, theirs: &Media, path: &Path) -> Id {
        let mut media = theirs.clone();
        media.id = free_id(&theirs.id, &mut self.taken);
        if !self.is_home() {
            media.path = path.display().to_string();
        }
        let rate = self.project.canvas.fps / self.origin.project.canvas.fps;
        if let Some(probe) = &mut media.probe {
            let frames = probe.frames.map(|frames| length_at(frames, rate));
            probe.frames = frames;
        }
        let id = media.id.clone();
        self.new_media.push(media);
        id
    }

    /// Renames every `{ media: id }`. None when the project it comes from doesn't have one.
    fn rename_media_in(&mut self, props: &mut Object) -> Option<()> {
        if props.len() == 1
            && let Some(Value::String(id)) = props.get_mut("media")
        {
            *id = self.media(id)?;
            return Some(());
        }
        let mut values = props.values_mut();
        values.try_for_each(|value| self.rename_media_at(value))
    }

    fn rename_media_at(&mut self, value: &mut Value) -> Option<()> {
        match value {
            Value::Object(object) => self.rename_media_in(object),
            Value::Array(list) => {
                let mut values = list.iter_mut();
                values.try_for_each(|value| self.rename_media_at(value))
            }
            _ => Some(()),
        }
    }

    fn rename_table_in(&mut self, params: &mut Object) {
        let Some(Value::String(look)) = params.get_mut("look") else {
            return;
        };
        if let Some(known) = self.tables.get(look) {
            look.clone_from(known);
            return;
        }
        let mut theirs = self.origin.project.luts.iter().flatten();
        let Some(theirs) = theirs.find(|table| table.id == *look) else {
            return;
        };
        let is_same =
            |ours: &&Arc<ProjectLut>| ours.size == theirs.size && ours.data == theirs.data;
        let new = match self.project.luts.iter().flatten().find(is_same) {
            Some(ours) => ours.id.clone(),
            None => {
                let ours = self.project.luts.iter().flatten();
                let taken = ours.map(|table| table.id.clone());
                let mut table = ProjectLut::clone(theirs);
                table.id = free_id(&theirs.id, &mut taken.collect());
                let id = table.id.clone();
                self.new_tables.push(table);
                id
            }
        };
        let old = std::mem::replace(look, new.clone());
        self.tables.insert(old, new);
    }

    /// The edits that bring in what these items need.
    fn ops(&self, carried: &[Carried]) -> Vec<Op> {
        let items = carried.iter().filter_map(|(_, new)| new.as_ref());
        let used: HashSet<_> = items.flat_map(|copy| names_in(&copy.item)).collect();
        let media = self
            .new_media
            .iter()
            .filter(|media| used.contains(&media.id));
        let media = media.filter_map(|media| object(media.to_value()));
        let mut ops: Vec<Op> = media.map(|media| AddMedia::new(media).into()).collect();
        let tables = self.new_tables.iter();
        let mut tables = tables.filter(|table| used.contains(&table.id)).peekable();
        if tables.peek().is_some() {
            let ours = self.project.luts.iter().flatten();
            let ours = ours.map(|table| table.to_value());
            let all: Vec<_> = ours.chain(tables.map(|table| table.to_value())).collect();
            let set = Object::from_iter([("luts".to_owned(), Value::Array(all))]);
            ops.push(UpdateProject::new(set).into());
        }
        ops
    }
}

fn object(value: Value) -> Option<Object> {
    match value {
        Value::Object(object) => Some(object),
        _ => None,
    }
}

fn free_id(old: &str, taken: &mut HashSet<Id>) -> Id {
    match taken.insert(old.to_owned()) {
        true => old.to_owned(),
        false => unique_id(without_number(old), taken),
    }
}

/// The ids of the media and the colour tables that an item names.
fn names_in(item: &Item) -> Vec<Id> {
    fn collect(value: &Value, names: &mut Vec<Id>) {
        match value {
            Value::Object(object) => object.iter().for_each(|(key, value)| match value {
                Value::String(id) if key == "media" || key == "look" => names.push(id.clone()),
                value => collect(value, names),
            }),
            Value::Array(list) => list.iter().for_each(|value| collect(value, names)),
            _ => {}
        }
    }
    let mut names = Vec::new();
    collect(&item.to_value(), &mut names);
    names
}

fn length_at(frames: Frame, rate: f64) -> Frame {
    (frames * rate).floor().max(1.0)
}

/// Keeps the seconds of an item in a project with another frame rate.
fn retime(item: &mut Item, rate: f64) {
    let scale = |frame: &mut Frame| *frame = (*frame * rate).floor();
    let lasts = |module: &mut TimedModule| module.duration = length_at(module.duration, rate);
    item.duration = length_at(item.duration, rate);
    let frames = [&mut item.in_frame, &mut item.fade_in, &mut item.fade_out];
    frames.into_iter().flatten().for_each(scale);
    item.animation
        .iter_mut()
        .flat_map(|slots| slots.values_mut())
        .for_each(lasts);
    if let Some(keys) = &mut item.keys {
        *keys = moved_keys(keys, |frame| (frame * rate).floor());
    }
    if let Some(keys) = &mut item.speed_keys {
        keys.iter_mut().for_each(|key| scale(&mut key.frame));
        keys.dedup_by_key(|key| key.frame);
    }
    if let Some(keys) = &mut item.gain_keys {
        keys.iter_mut().for_each(|key| scale(&mut key.frame));
        keys.dedup_by_key(|key| key.frame);
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::Timeline;
    use crate::clip_box::Rect;
    use crate::plan::{NewSize, resize_canvas};

    struct NoFonts;

    impl TextRuler for NoFonts {
        fn area(&mut self, _: &Timeline, _: f64, _: &str) -> Option<Rect> {
            None
        }

        fn whole_words_size(&mut self, _: &Timeline, _: &str) -> Option<f64> {
            None
        }
    }

    fn project(fps: u32, media: Value, items: Value) -> Arc<Project> {
        let project = json!({
            "format": "uncut/0", "name": "Small",
            "canvas": { "width": 1920, "height": 1080, "fps": fps },
            "media": media,
            "tracks": [
                { "id": "titles", "kind": "text", "name": "Text", "items": items[0] },
                { "id": "over", "kind": "video", "name": "Over", "items": items[2] },
                { "id": "main", "kind": "video", "role": "main", "name": "Main", "items": items[1] },
            ],
        });
        Arc::new(Project::from_value(project).unwrap())
    }

    fn film(id: &str, path: &str) -> Value {
        json!({ "id": id, "kind": "video", "name": path, "path": path,
            "probe": { "frames": 600, "fps": 30, "hasAudio": true } })
    }

    fn origin() -> Origin {
        let items = json!([
            [{ "id": "words", "type": "text", "text": "Day four", "start": 0, "duration": 30 }],
            [{ "id": "a", "type": "clip", "media": "film", "in": 60, "duration": 90 },
             { "id": "b", "type": "clip", "media": "sea", "in": 0, "duration": 60 }],
            [{ "id": "panel", "type": "graphic", "src": "graphics/panel.js", "start": 40, "duration": 30 }],
        ]);
        let media = json!([
            film("film", "media/film.mp4"),
            film("sea", "/footage/sea.mp4")
        ]);
        Origin {
            project: project(30, media, items),
            folder: "/movies/One.uncut".into(),
        }
    }

    fn paste_all(origin: &Origin, into: &Desk, folder: &str) -> (PastedAcross, Arc<Project>) {
        let ids = ["words", "panel", "a", "b"].map(str::to_owned);
        let copied = Desk::new(Arc::clone(&origin.project)).copy(&ids);
        let across = into.paste_from(origin, &copied, Path::new(folder), 0.0, &mut NoFonts);
        let across = across.unwrap();
        let after = into.draft(&across.pasted.plan.ops).unwrap();
        (across, after)
    }

    #[test]
    fn a_paste_into_another_project_brings_its_media_and_keeps_its_seconds() {
        let origin = origin();
        let media = json!([
            film("film", "media/other.mp4"),
            film("m-1", "/footage/sea.mp4")
        ]);
        let desk = Desk::new(project(60, media, json!([[], [], []])));
        let (across, after) = paste_all(&origin, &desk, "/movies/Two.uncut");
        assert_eq!(across.left_out, ["Graphic: panel.js"]);
        let paths: Vec<_> = after.media.iter().map(|media| &*media.path).collect();
        let film = "/movies/One.uncut/media/film.mp4";
        assert_eq!(paths, ["media/other.mp4", "/footage/sea.mp4", film]);
        assert_eq!(after.media[2].probe.as_ref().unwrap().frames, Some(1200.0));
        let clips = &after.main_track().unwrap().items;
        assert_eq!(clips[0].media.as_ref(), Some(&after.media[2].id));
        assert_eq!((clips[0].in_frame, clips[0].duration), (Some(120.0), 180.0));
        assert_eq!(clips[1].media.as_deref(), Some("m-1"));
        assert_eq!(after.tracks[0].items[0].duration, 60.0);
    }

    #[test]
    fn a_paste_at_home_takes_everything_and_adds_no_media() {
        let origin = origin();
        let desk = Desk::new(Arc::clone(&origin.project));
        let (across, after) = paste_all(&origin, &desk, "/movies/One.uncut");
        assert!(across.left_out.is_empty());
        assert_eq!(after.media.len(), 2);
        assert_eq!(after.main_track().unwrap().items.len(), 4);
    }

    #[test]
    fn a_clip_framed_for_another_shape_is_fitted_to_the_film_it_goes_into() {
        let clip = json!({ "id": "b", "type": "clip", "media": "sea", "duration": 90 });
        let mut media = film("sea", "/footage/sea.mp4");
        media["probe"]["width"] = json!(1920);
        media["probe"]["height"] = json!(1080);
        let wide = Desk::new(project(30, json!([media]), json!([[], [clip], []])));
        let size = NewSize {
            width: 1080.0,
            height: 1920.0,
            keeps_places: false,
        };
        let ops = resize_canvas(wide.project(), size, &mut NoFonts).ops;
        let tall = Desk::new(wide.draft(&ops).unwrap());
        let own_box = json!([{ "op": "update_item", "item": "b", "set": { "madeFor": null,
            "transform": { "x": -1500, "y": 0, "w": 3413.33, "h": 1920, "fit": "cover" } } }]);
        let framed = tall.draft(&Vec::<Op>::from_value(own_box).unwrap());
        let paste = |project: &Arc<Project>, into: &Desk| {
            let copied = Desk::new(Arc::clone(project)).copy(&["b".to_owned()]);
            let origin = Origin {
                project: Arc::clone(project),
                folder: "/movies/Tall.uncut".into(),
            };
            let folder = Path::new("/movies/Wide.uncut");
            let across = into.paste_from(&origin, &copied, folder, 90.0, &mut NoFonts);
            let after = into.draft(&across.unwrap().pasted.plan.ops).unwrap();
            let track = after.main_track().unwrap().clone();
            assert_eq!(track.items.len(), 2);
            Item::clone(&track.items[1])
        };
        let framed = paste(&framed.unwrap(), &wide).transform.unwrap();
        assert_eq!((framed.x, framed.w), (Some(0.0), Some(1920.0)));
        let back = paste(tall.project(), &wide);
        assert_eq!((back.transform, back.made_for), (None, None));
        let there = paste(wide.project(), &tall);
        let resized = &tall.project().main_track().unwrap().items[0];
        assert_eq!(there.transform, resized.transform);
        assert!(there.made_for.is_some());
    }
}
