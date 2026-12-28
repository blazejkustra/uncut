//! A finished edit without its footage: kept as a template, and put on another timeline with other
//! clips and other words.

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::{Value, json};
use uncut_model::{
    Canvas, Frame, Id, Item, ItemType, JsonField, Media, MediaKind, MediaProbe, Op, Project,
    SetTransition, TrackKind, UpdateMedia, UpdateProject,
};

use super::clipboard::{Copied, Pasted};
use super::desk::Desk;
use super::fields::Fields;
use super::reshape::{TextRuler, fit_items};
use super::{Plan, Planned};
use crate::text::name_shipped_font;

/// The slowest a clip gets that is too short for its place.
const SLOWEST: f64 = 0.25;

/// The items of a timeline, first to last.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Film(Vec<FilmItem>);

#[derive(Clone, Debug, PartialEq)]
struct FilmItem {
    copied: Copied,
    /// How it comes in, on the main track.
    transition: Option<Value>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilmPart {
    Picture,
    Sound,
    Text,
}

/// Something in a film that is exchanged.
#[derive(Clone, Debug, PartialEq)]
pub struct FilmPlace {
    pub item: Id,
    pub part: FilmPart,
    pub shown: String,
    pub start: Frame,
    pub length: Frame,
}

/// What goes into a place.
#[derive(Clone, Debug, PartialEq)]
pub enum FilmFill {
    Media(Id),
    Text(String),
}

impl Film {
    pub fn to_value(&self) -> Value {
        let items = self.0.iter().map(|FilmItem { copied, transition }| {
            json!({
                "item": copied.item.to_value(),
                "track": copied.track,
                "kind": copied.kind.to_string(),
                "isMain": copied.is_main,
                "offset": copied.offset,
                "transition": transition,
            })
        });
        items.collect()
    }

    /// None for what isn't a film.
    pub fn from_value(value: &Value) -> Option<Self> {
        let items = value.as_array()?.iter().map(|value| {
            let kind = match value["kind"].as_str()? {
                "video" => TrackKind::Video,
                "audio" => TrackKind::Audio,
                "text" => TrackKind::Text,
                _ => return None,
            };
            let transition = value["transition"].is_object();
            Some(FilmItem {
                copied: Copied {
                    item: Arc::new(Item::from_value(value["item"].clone()).ok()?),
                    track: value["track"].as_str()?.to_owned(),
                    kind,
                    is_main: value["isMain"].as_bool()?,
                    offset: value["offset"].as_f64()?,
                },
                transition: transition.then(|| value["transition"].clone()),
            })
        });
        items.collect::<Option<Vec<_>>>().map(Self)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn length(&self) -> Frame {
        let ends = self.0.iter();
        let ends = ends.map(|it| it.copied.offset + it.copied.item.duration);
        ends.fold(0.0, f64::max)
    }

    /// `name_of` gives the new name of a script in `graphics/`.
    pub fn rename_graphics(&mut self, name_of: impl Fn(&str) -> String) {
        for it in &mut self.0 {
            let src = it.copied.item.src.as_deref();
            let Some(name) = src.and_then(|src| src.strip_prefix("graphics/")) else {
                continue;
            };
            let src = format!("graphics/{}", name_of(name));
            Arc::make_mut(&mut it.copied.item).src = Some(src);
        }
    }

    /// The scripts its graphics are drawn by, as names in `graphics/`.
    pub fn graphics(&self) -> Vec<String> {
        let items = self.0.iter().filter_map(|it| it.copied.item.src.as_deref());
        let names = items.filter_map(|src| src.strip_prefix("graphics/"));
        let mut names: Vec<_> = names.map(str::to_owned).collect();
        names.sort();
        names.dedup();
        names
    }

    /// The sound of a clip that lies beside it takes the clip's new media.
    fn owner(&self, item: &Item) -> Option<&Item> {
        let link = item
            .link
            .as_ref()
            .filter(|_| item.item_type == ItemType::Audio)?;
        let mut clips = self.0.iter().map(|it| &*it.copied.item);
        clips.find(|clip| {
            clip.item_type == ItemType::Clip
                && clip.link.as_ref() == Some(link)
                && clip.media == item.media
        })
    }

    /// In the order of time. `name_of` tells what a media is called.
    pub fn places(&self, name_of: &dyn Fn(&str) -> Option<String>) -> Vec<FilmPlace> {
        let places = self.0.iter().filter_map(|it| {
            let item = &it.copied.item;
            let part = match item.item_type {
                ItemType::Clip => FilmPart::Picture,
                ItemType::Audio if self.owner(item).is_none() => FilmPart::Sound,
                ItemType::Text => FilmPart::Text,
                _ => return None,
            };
            let media = || name_of(item.media.as_ref()?);
            let shown = match part {
                FilmPart::Text => item.text.clone().unwrap_or_default(),
                _ => item.name.clone().or_else(media).unwrap_or_default(),
            };
            Some(FilmPlace {
                item: item.id.clone(),
                part,
                shown,
                start: it.copied.offset,
                length: item.duration,
            })
        });
        places.collect()
    }
}

/// A clip plays from its middle. One that is too short plays slower, and a ramp stays.
fn with_media(item: &Item, media: &Media) -> Item {
    let mut item = item.clone();
    item.media = Some(media.id.clone());
    item.name = None;
    item.in_frame = Some(0.0);
    item.reverse = None;
    item.linked_to = None;
    let frames = media.probe.as_ref().and_then(|probe| probe.frames);
    let frames = frames.filter(|frames| *frames > 0.0 && media.kind != MediaKind::Image);
    let Some(frames) = frames else {
        item.speed = None;
        item.speed_keys = None;
        return item;
    };
    if item.source_span() > frames {
        item.speed_keys = None;
        let speed = (frames / item.duration).clamp(SLOWEST, 1.0);
        item.speed = Some((speed * 1000.0).floor() / 1000.0);
    }
    let room = frames - item.source_span();
    if item.item_type == ItemType::Clip && room > 0.0 {
        item.in_frame = Some((room / 2.0).floor());
    }
    item
}

/// The project on another canvas, with the lengths of its media in the new frames.
fn with_canvas(project: &Project, canvas: &Canvas) -> (Project, Vec<Op>) {
    let mut changed = project.clone();
    let faster = canvas.fps / project.canvas.fps;
    let set = Fields::new().value("canvas", canvas.to_value());
    let mut ops: Vec<Op> = vec![UpdateProject::new(set.into_object()).into()];
    changed.canvas = canvas.clone();
    for media in changed.media.iter_mut().filter(|_| faster != 1.0) {
        let mut probe = media.probe.clone().unwrap_or_else(MediaProbe::new);
        let Some(frames) = probe.frames else { continue };
        probe.frames = Some((frames * faster).round());
        let set = Fields::new().value("probe", probe.to_value()).into_object();
        ops.push(UpdateMedia::new(media.id.clone(), set).into());
        Arc::make_mut(media).probe = Some(probe);
    }
    (changed, ops)
}

impl Desk {
    /// The whole edit as a film to fill again. Captions stay behind: they belong to what was said.
    pub fn film(&self) -> Planned<Film> {
        let spots = self.spots();
        let all: Vec<Id> = spots.map(|spot| spot.item.id.clone()).collect();
        let copied = self.copy(&all);
        if copied.is_empty() {
            return Err("Put something on the timeline first.".to_owned());
        }
        if copied
            .iter()
            .any(|it| it.item.item_type == ItemType::Sequence)
        {
            return Err(
                "This edit has nested clips. Take them apart first, then save the template."
                    .to_owned(),
            );
        }
        let first = self.spots().map(|spot| spot.start).fold(f64::MAX, f64::min);
        let items = copied.into_iter().map(|copied| {
            let transition = copied.item.transition_in.as_ref();
            let transition = transition.map(JsonField::to_value);
            FilmItem {
                copied: Copied {
                    offset: copied.offset + first.max(0.0),
                    ..copied
                },
                transition,
            }
        });
        Ok(Film(items.collect()))
    }

    /// Puts a film after what is on the timeline. An empty project takes the film's canvas too, and
    /// any other has the film fitted to its own. A picture without a clip isn't brought, and a text
    /// without new words keeps its own.
    pub fn use_film(
        &self,
        film: &Film,
        canvas: &Canvas,
        fills: &HashMap<Id, FilmFill>,
        ruler: &mut dyn TextRuler,
    ) -> Planned<Pasted> {
        let project = self.project();
        if project.canvas == *canvas {
            return self.fill_film(film, fills);
        }
        let is_empty = project.tracks.iter().all(|track| track.items.is_empty());
        if !is_empty {
            if project.canvas.fps != canvas.fps {
                return Err(format!(
                    "This template runs at {} fps and this project at {}. Use it in an empty project.",
                    canvas.fps, project.canvas.fps
                ));
            }
            let mut pasted = self.fill_film(film, fills)?;
            let made = self.draft(&pasted.plan.ops)?;
            let fitted = fit_items(&made, canvas, &pasted.items, ruler);
            pasted.plan.ops.extend(fitted);
            return Ok(pasted);
        }
        let (changed, ops) = with_canvas(project, canvas);
        let mut pasted = Desk::new(Arc::new(changed)).fill_film(film, fills)?;
        pasted.plan.ops.splice(0..0, ops);
        Ok(pasted)
    }

    fn fill_film(&self, film: &Film, fills: &HashMap<Id, FilmFill>) -> Planned<Pasted> {
        let media_of = |item: &Item| {
            let place = film.owner(item).unwrap_or(item);
            let Some(FilmFill::Media(id)) = fills.get(&place.id) else {
                return None;
            };
            let mut all = self.project().media.iter();
            all.find(|media| media.id == *id)
        };
        let filled = |item: &Item| -> Option<Item> {
            match item.item_type {
                ItemType::Clip => {
                    let media = media_of(item)?;
                    (media.kind != MediaKind::Audio).then(|| with_media(item, media))
                }
                ItemType::Audio => {
                    let media = media_of(item)?;
                    let probe = media.probe.as_ref();
                    let has_sound = media.kind == MediaKind::Audio
                        || probe.is_some_and(|probe| probe.has_audio == Some(true));
                    has_sound.then(|| with_media(item, media))
                }
                ItemType::Text => {
                    let mut item = item.clone();
                    if let Some(FilmFill::Text(text)) = fills.get(&item.id) {
                        item.text = Some(text.clone());
                    }
                    name_shipped_font(self.project(), item.item_type, &mut item.style);
                    Some(item)
                }
                _ => Some(item.clone()),
            }
        };
        let kept: Vec<_> = film
            .0
            .iter()
            .filter_map(|it| {
                let copied = Copied {
                    item: Arc::new(filled(&it.copied.item)?),
                    ..it.copied.clone()
                };
                Some((copied, it.transition.as_ref()))
            })
            .collect();
        let has_main = film.0.iter().any(|it| it.copied.is_main);
        if has_main && !kept.iter().any(|(copied, _)| copied.is_main) {
            return Err("Choose at least one clip for this template.".to_owned());
        }
        let copied: Vec<_> = kept.iter().map(|(copied, _)| copied.clone()).collect();
        let end = self.spots().map(|spot| spot.end()).fold(0.0, f64::max);
        let mut pasted = self.paste(&copied, end)?;
        let first_on_main = kept.iter().position(|(copied, _)| copied.is_main);
        let transitions = kept.iter().zip(&pasted.items).enumerate();
        let transitions = transitions.filter_map(|(index, ((copied, transition), id))| {
            let follows = copied.is_main && Some(index) != first_on_main;
            let transition = (*transition).filter(|_| follows)?;
            Some(Op::from(SetTransition::new(id.clone(), transition.clone())))
        });
        let transitions: Vec<_> = transitions.collect();
        pasted.plan = Plan::new(
            pasted.plan.ops.into_iter().chain(transitions).collect(),
            "Use a template",
        );
        Ok(pasted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Timeline;
    use crate::clip_box::Rect;

    struct NoFonts;

    impl TextRuler for NoFonts {
        fn area(&mut self, _: &Timeline, _: Frame, _: &str) -> Option<Rect> {
            None
        }

        fn whole_words_size(&mut self, _: &Timeline, _: &str) -> Option<f64> {
            None
        }
    }

    fn media(id: &str, frames: u32) -> Value {
        json!({ "id": id, "kind": "video", "name": id, "path": format!("{id}.mp4"),
                "probe": { "frames": frames, "hasAudio": true } })
    }

    fn project(media: Value, main: Value, texts: Value) -> Arc<Project> {
        let project = json!({
            "format": "uncut/0", "name": "Film", "media": media,
            "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "tracks": [
                { "id": "t", "kind": "text", "name": "Titles", "items": texts },
                { "id": "v", "kind": "video", "name": "Main", "role": "main", "items": main },
            ],
        });
        Arc::new(Project::from_value(project).unwrap())
    }

    #[test]
    fn a_film_takes_other_clips_and_other_words() {
        let main = json!([
            { "id": "a", "type": "clip", "media": "old", "in": 100, "duration": 60 },
            { "id": "b", "type": "clip", "media": "old", "in": 200, "duration": 60,
              "transitionIn": { "module": "transition.fade", "duration": 10 } },
        ]);
        let texts = json!([
            { "id": "title", "type": "text", "start": 30, "duration": 60, "text": "Old", "style": { "color": "fg" } },
        ]);
        let desk = Desk::new(project(json!([media("old", 900)]), main, texts));
        let film = Film::from_value(&desk.film().unwrap().to_value()).unwrap();
        let places = film.places(&|_| None);
        let parts: Vec<_> = places.iter().map(|place| place.part).collect();
        assert_eq!(
            parts,
            [FilmPart::Picture, FilmPart::Text, FilmPart::Picture]
        );

        let media = json!([media("long", 660), media("short", 15)]);
        let other = project(media, json!([]), json!([]));
        let canvas = Canvas {
            fps: 60.0,
            ..other.canvas.clone()
        };
        let other = Desk::new(other);
        let clip = |id: &str| FilmFill::Media(id.to_owned());
        let fills = HashMap::from([
            ("a".to_owned(), clip("long")),
            ("b".to_owned(), clip("short")),
            ("title".to_owned(), FilmFill::Text("New".to_owned())),
        ]);
        let used = other.use_film(&film, &canvas, &fills, &mut NoFonts);
        let used = used.unwrap();
        let sent: Vec<Value> = used.plan.ops.iter().map(JsonField::to_value).collect();
        assert_eq!(sent[0]["set"]["canvas"]["fps"], 60);
        assert_eq!(sent[2]["set"]["probe"]["frames"], 30);
        let item = |index: usize| &sent[index + 3]["item"];
        assert_eq!(
            (&item(0)["media"], &item(0)["in"]),
            (&json!("long"), &json!(630))
        );
        assert_eq!(
            (&item(1)["text"], &item(1)["start"]),
            (&json!("New"), &json!(30))
        );
        assert_eq!(
            (&item(2)["media"], &item(2)["speed"]),
            (&json!("short"), &json!(0.5))
        );
        assert_eq!(sent[6]["op"], "set_transition");
    }
}
