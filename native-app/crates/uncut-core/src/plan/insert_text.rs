use std::collections::{HashMap, HashSet};

use serde_json::Value;
use uncut_compat::json;
use uncut_compat::number::round;
use uncut_model::{Frame, Id, JsonField, Object, Op, TimedModule, TrackKind};

use super::add::DefaultLengths;
use super::background::Added;
use super::desk::Desk;
use super::fields::{Fields, NewTrack};
use super::room::Busy;
use super::{Plan, Planned};
use crate::arrange::{group_around, taken_ids, unique_id};
use crate::builtin::TEXT_LOOK_MANIFESTS;
use crate::captions::caption_height;
use crate::text::{TextLook, safe_margin};

/// The `look` blocks of the manifests of plugins, by the ids of their modules.
pub type PluginLooks = HashMap<String, Value>;

/// A text to add in a look.
#[derive(Clone, Debug, Default)]
pub struct TextRequest {
    /// The id of a text style.
    pub look: String,
    pub text: Option<String>,
    pub start: Frame,
    pub duration: Frame,
    pub id: Option<String>,
    /// What the id is made from when there is none. Left out it's the look's name.
    pub id_base: Option<String>,
    /// Over the look's, field by field.
    pub style: Object,
    pub transform: Object,
    /// The moves in place of the look's.
    pub moves: Moves,
    /// Without the texts the look comes with.
    pub alone: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Moves {
    #[default]
    OfLook,
    None,
    /// By slot.
    Own(Object),
}

#[derive(Clone, Debug, PartialEq)]
pub struct InsertedText {
    pub ops: Vec<Op>,
    /// The text, and after it those that came with its look.
    pub items: Vec<Id>,
}

/// A tile of the Text tab.
#[derive(Clone, Debug, PartialEq)]
pub struct TextPreset {
    pub id: String,
    pub look: String,
    pub label: String,
    pub text: String,
    pub is_from_plugin: bool,
}

/// A look with the parts of it that only a new text needs.
struct Look<'a> {
    id: &'a str,
    fields: &'a Value,
    drawn: TextLook,
    is_builtin: bool,
}

/// What a look gives an item.
pub(crate) struct LookItem {
    pub transform: Object,
    pub style: Object,
    pub animation: Option<Object>,
}

impl<'a> Look<'a> {
    fn find(id: &'a str, plugins: &'a PluginLooks) -> Option<Self> {
        let mut manifests = TEXT_LOOK_MANIFESTS.iter();
        let builtin = manifests.find(|manifest| manifest["id"] == id);
        let is_builtin = builtin.is_some();
        let fields = builtin.map(|manifest| &manifest["look"]);
        let fields = fields.or_else(|| plugins.get(id))?;
        Some(Self {
            id,
            fields,
            drawn: TextLook::from_manifest(fields),
            is_builtin,
        })
    }

    fn id_base(&self) -> &'a str {
        if self.is_builtin {
            return self.id.strip_prefix("text.").unwrap_or(self.id);
        }
        self.id.rsplit('.').next().unwrap_or(self.id)
    }

    /// The text it shows when nothing else is asked for.
    fn text(&self) -> String {
        let own = self.fields["text"].as_str();
        let name = || {
            let mut manifests = TEXT_LOOK_MANIFESTS.iter();
            let manifest = manifests.find(|manifest| manifest["id"] == self.id)?;
            manifest["name"].as_str()
        };
        own.or_else(name).unwrap_or_default().to_owned()
    }

    /// The looks it comes with: their id, text, and how much lower they are in shares of the
    /// canvas.
    fn companions(&self) -> impl Iterator<Item = (&'a str, &'a str, f64)> + use<'a> {
        let with = self.fields["with"].as_array().into_iter().flatten();
        with.filter_map(|other| {
            let lower = other["dy"].as_f64().unwrap_or(0.0);
            Some((other["look"].as_str()?, other["text"].as_str()?, lower))
        })
    }

    fn item(&self, desk: &Desk, duration: Frame) -> LookItem {
        self.item_in(desk, duration, desk.project().canvas.height)
    }

    /// `height` is what the size of the letters is a share of.
    fn item_in(&self, desk: &Desk, duration: Frame, height: f64) -> LookItem {
        let project = desk.project();
        let canvas = &project.canvas;
        let look = &self.drawn;
        let margin = safe_margin(canvas, project.theme.as_ref());
        let y = round(canvas.height * look.y);
        let transform = if look.span {
            Fields::new()
                .number("x", margin)
                .number("y", y)
                .number("w", canvas.width - 2.0 * margin)
        } else {
            Fields::new()
                .number("x", round(canvas.width * look.x))
                .number("y", y)
                .when(look.w.is_some(), |fields| {
                    fields.number("w", round(canvas.width * look.w.unwrap_or_default()))
                })
        };
        let size = round(height * look.size);
        let style = if self.is_builtin {
            Fields::new()
                .text("preset", self.id)
                .number("size", size)
                .number("weight", look.weight)
        } else {
            self.snapshot(size)
        };
        let moves = &self.fields["animation"];
        let slot = |name: &str| {
            let module = moves[name]["module"].as_str()?;
            let seconds = moves[name]["seconds"].as_f64().unwrap_or(0.0);
            let frames = round(seconds * canvas.fps).min(duration).max(1.0);
            let animation = TimedModule {
                params: moves[name]["params"].as_object().cloned(),
                ..TimedModule::new(module.to_owned(), frames)
            };
            Some((name.to_owned(), animation.to_value()))
        };
        let animation: Object = ["in", "out"].into_iter().filter_map(slot).collect();
        LookItem {
            transform: transform.into_object(),
            style: style.into_object(),
            animation: Some(animation).filter(|animation| !animation.is_empty()),
        }
    }

    /// Everything a look says, in canvas pixels. The text of a plugin's look carries it whole, so
    /// that it stays the same without the plugin.
    fn snapshot(&self, size: f64) -> Fields {
        let look = &self.drawn;
        let align = self.fields["align"].as_str().unwrap_or_default();
        let stroke = look.stroke.as_ref();
        let stroke = stroke.map(|stroke| (stroke, stroke.width * size));
        let stroke = stroke.filter(|(_, width)| *width > 0.0);
        let stroke = stroke.map_or(Value::Bool(false), |(stroke, width)| {
            let color = stroke.color.as_deref().filter(|color| !color.is_empty());
            let fields = Fields::new().number("width", to_hundredth(width));
            let fields = match color {
                Some(color) => fields.text("color", color),
                None => fields,
            };
            fields.into_value()
        });
        let shadow = self.fields["shadow"].as_object();
        let background = self.fields["background"].as_object();
        Fields::new()
            .number("size", size)
            .number("weight", look.weight)
            .text("font", &look.font)
            .number("tracking", look.tracking)
            .number("lineHeight", look.line_height)
            .text("color", &look.color)
            .when(!align.is_empty(), |fields| fields.text("align", align))
            .when(look.uppercase, |fields| fields.flag("uppercase", true))
            .value("stroke", stroke)
            .value("shadow", in_pixels(shadow, &["x", "y", "blur"], size))
            .value(
                "background",
                in_pixels(background, &["padding", "radius"], size),
            )
    }
}

/// A part of a look with its lengths in pixels, to a hundredth. False for one it doesn't have.
fn in_pixels(part: Option<&Object>, lengths: &[&str], size: f64) -> Value {
    let Some(part) = part else {
        return Value::Bool(false);
    };
    let fields = part.iter().map(|(key, value)| {
        let Some(number) = value.as_f64() else {
            return (key.clone(), value.clone());
        };
        let is_length = lengths.contains(&key.as_str());
        let pixels = if is_length { number * size } else { number };
        (key.clone(), json::number(to_hundredth(pixels)))
    });
    Value::Object(fields.collect())
}

fn to_hundredth(pixels: f64) -> f64 {
    round(pixels * 100.0) / 100.0
}

struct TextTrack {
    id: Id,
    is_locked: bool,
    /// Where texts are on it.
    spans: Vec<(Frame, Frame)>,
}

/// The text tracks, with what an edit has put on them.
struct TextTracks {
    /// From the top.
    tracks: Vec<TextTrack>,
    /// Hidden ones count too.
    count: usize,
}

impl TextTracks {
    fn new(desk: &Desk) -> Self {
        let texts = desk.project().tracks.iter();
        let texts: Vec<_> = texts
            .filter(|track| track.kind == TrackKind::Text)
            .collect();
        let shown = texts.iter().filter(|track| track.hidden != Some(true));
        let tracks = shown.map(|track| TextTrack {
            id: track.id.clone(),
            is_locked: track.locked == Some(true),
            spans: Busy::new(track, None).spans().to_vec(),
        });
        Self {
            tracks: tracks.collect(),
            count: texts.len(),
        }
    }

    /// The uppermost track with room, else a new one over all others.
    fn place(
        &mut self,
        start: Frame,
        duration: Frame,
        taken: &mut HashSet<Id>,
        ops: &mut Vec<Op>,
    ) -> Id {
        let end = start + duration;
        let has_room = |track: &&mut TextTrack| {
            let mut spans = track.spans.iter();
            !track.is_locked && spans.all(|(from, to)| *to <= start || end <= *from)
        };
        if let Some(track) = self.tracks.iter_mut().find(has_room) {
            track.spans.push((start, end));
            return track.id.clone();
        }
        self.count += 1;
        let new = NewTrack {
            id: unique_id("text", taken),
            kind: TrackKind::Text,
            name: format!("Text {}", self.count),
        };
        ops.push(new.at(0));
        let track = TextTrack {
            id: new.id.clone(),
            is_locked: false,
            spans: vec![(start, end)],
        };
        self.tracks.insert(0, track);
        new.id
    }
}

impl Desk {
    /// The look for captions, with room for two lines above the margin. None for a look that doesn't
    /// come with the app.
    pub(crate) fn caption_look(&self, look: &str, duration: Frame) -> Option<LookItem> {
        let plugins = PluginLooks::new();
        let canvas = &self.project().canvas;
        let look = Look::find(look, &plugins)?;
        let height = caption_height(canvas);
        let mut item = look.item_in(self, duration, height);
        let two_lines = 2.0 * height * look.drawn.size * look.drawn.line_height;
        let lowest = canvas.height - safe_margin(canvas, self.project().theme.as_ref()) - two_lines;
        let is_too_low = item.transform["y"].as_f64().is_some_and(|y| y > lowest);
        if is_too_low {
            json::insert(&mut item.transform, "y", round(lowest).to_value());
        }
        Some(item)
    }

    /// Adds a text in a look, and the texts the look comes with, on the uppermost text tracks with
    /// room, else on new ones over everything.
    pub fn insert_text(
        &self,
        request: &TextRequest,
        plugins: &PluginLooks,
    ) -> Planned<InsertedText> {
        let look = Look::find(&request.look, plugins).ok_or_else(|| {
            format!(
                "There's no text look called {}. modules_list with kind \"text-style\" lists them.",
                request.look
            )
        })?;
        let (start, duration) = (request.start, request.duration);
        let is_whole = |frame: Frame| frame.is_finite() && frame.fract() == 0.0;
        if !is_whole(start) || start < 0.0 || !is_whole(duration) || duration < 1.0 {
            return Err(
                "start must be a frame (0 or more) and duration at least 1 frame.".to_owned(),
            );
        }
        let mut taken = taken_ids(self.project());
        if let Some(id) = &request.id
            && !taken.insert(id.clone())
        {
            return Err(format!(
                "The id \"{id}\" is already used in this project: pick another, or leave id out."
            ));
        }

        let mut tracks = TextTracks::new(self);
        let mut ops = Vec::new();
        let base = look.item(self, duration);
        let transform = merged(base.transform, &request.transform);
        let animation = match &request.moves {
            Moves::OfLook => base.animation,
            Moves::None => None,
            Moves::Own(own) => Some(own.clone()),
        };
        let track = tracks.place(start, duration, &mut taken, &mut ops);
        let id = request.id.clone().unwrap_or_else(|| {
            let base = request.id_base.as_deref();
            unique_id(base.unwrap_or(look.id_base()), &mut taken)
        });
        let companions = look.companions().filter(|_| !request.alone);
        let companions: Vec<_> = companions
            .filter_map(|(id, text, lower)| Some((Look::find(id, plugins)?, text, lower)))
            .collect();
        let group = (!companions.is_empty()).then(|| group_around(self.project(), &id, &[]));
        let text = request.text.clone().unwrap_or_else(|| look.text());
        let item = |id: &str, text: &str, look: LookItem| {
            Fields::new()
                .text("id", id)
                .text("type", "text")
                .number("start", start)
                .number("duration", duration)
                .text("text", text)
                .value("transform", look.transform.into())
                .value("style", look.style.into())
                .when(look.animation.is_some(), |fields| {
                    fields.value("animation", look.animation.unwrap_or_default().into())
                })
                .when(group.is_some(), |fields| {
                    fields.text("group", group.as_deref().unwrap_or_default())
                })
        };
        let main = LookItem {
            transform: transform.clone(),
            style: merged(base.style, &request.style),
            animation: animation.clone(),
        };
        ops.push(item(&id, &text, main).insert_on(&track));
        let mut items = vec![id];
        for (other, text, lower) in companions {
            let mut fields = other.item(self, duration);
            let id = unique_id(other.id_base(), &mut taken);
            let y = transform
                .get("y")
                .and_then(Value::as_f64)
                .unwrap_or(f64::NAN);
            let y = round(y + lower * self.project().canvas.height);
            if let Some(x) = transform.get("x").filter(|_| !other.drawn.span) {
                fields.transform.insert("x".to_owned(), x.clone());
            }
            fields.transform.insert("y".to_owned(), json::number(y));
            fields.animation = match &request.moves {
                Moves::None => None,
                _ => animation.clone().or(fields.animation),
            };
            let track = tracks.place(start, duration, &mut taken, &mut ops);
            ops.push(item(&id, text, fields).insert_on(&track));
            items.push(id);
        }
        Ok(InsertedText { ops, items })
    }

    /// Adds a tile of the Text tab at the playhead, or with its first line where it was dropped on
    /// the canvas.
    pub fn add_text(
        &self,
        preset: &TextPreset,
        playhead: Frame,
        dropped_at: Option<(f64, f64)>,
        plugins: &PluginLooks,
        lengths: DefaultLengths,
    ) -> Planned<AddedText> {
        let start = playhead.floor().max(0.0);
        let duration = lengths.text_frames(self.fps());
        let look = Look::find(&preset.look, plugins);
        let look = look.map(|look| look.drawn);
        let transform = dropped_at.zip(look).map(|((x, y), look)| {
            let line = self.project().canvas.height * look.size * look.line_height;
            Fields::new()
                .when(!look.span, |fields| fields.number("x", round(x)))
                .number("y", round(y - line / 2.0))
                .into_object()
        });
        let id_base = if preset.is_from_plugin {
            preset.id.rsplit('.').next().unwrap_or(&preset.id)
        } else {
            &preset.id
        };
        let request = TextRequest {
            look: preset.look.clone(),
            text: Some(preset.text.clone()),
            start,
            duration,
            id_base: Some(id_base.to_owned()),
            transform: transform.unwrap_or_default(),
            ..TextRequest::default()
        };
        let inserted = self.insert_text(&request, plugins)?;
        let item = inserted.items[0].clone();
        let settled = moves_in_frames(&inserted.ops, &item).min(duration - 1.0);
        Ok(AddedText {
            added: Added {
                plan: Plan::new(inserted.ops, format!("Add {}", preset.label.to_lowercase())),
                item,
                start,
            },
            show: (settled > 0.0).then_some(start + settled),
        })
    }
}

/// A text put on the timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct AddedText {
    pub added: Added,
    /// Where the playhead goes to show it once it has moved in. None for its start.
    pub show: Option<Frame>,
}

/// How long the move in of an inserted item lasts.
fn moves_in_frames(ops: &[Op], id: &str) -> Frame {
    let added = ops.iter().find_map(|op| match op {
        Op::InsertItem(op) if op.item.get("id")? == id => Some(&op.item),
        _ => None,
    });
    let frames = added.and_then(|item| item.get("animation")?.get("in")?.get("duration")?.as_f64());
    frames.unwrap_or(0.0)
}

fn merged(mut base: Object, over: &Object) -> Object {
    for (key, value) in over {
        json::insert(&mut base, key, value.clone());
    }
    base
}

/// The tiles of the Text tab that come with the app.
pub fn text_presets() -> Vec<TextPreset> {
    let first = [
        ("title", "text.title", "Title"),
        ("text", "text.header", "Text"),
        ("lower-third", "text.lower-third", "Lower third"),
    ];
    let curated = [
        "text.big-title",
        "text.kicker-title",
        "text.highlight",
        "text.caption",
        "text.stroke-title",
        "text.outline",
        "text.boxed-label",
        "text.quote",
        "text.chapter",
    ];
    let preset = |id: &str, look: &str, label: &str, text: String| TextPreset {
        id: id.to_owned(),
        look: look.to_owned(),
        label: label.to_owned(),
        text,
        is_from_plugin: false,
    };
    let plugins = PluginLooks::new();
    let first = first
        .into_iter()
        .map(|(id, look, label)| preset(id, look, label, label.to_owned()));
    let curated = curated.into_iter().filter_map(|id| {
        let look = Look::find(id, &plugins)?;
        let mut manifests = TEXT_LOOK_MANIFESTS.iter();
        let manifest = manifests.find(|manifest| manifest["id"] == id)?;
        let label = manifest["name"].as_str()?;
        Some(preset(look.id_base(), id, label, look.text()))
    });
    first.chain(curated).collect()
}
