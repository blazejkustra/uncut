use std::sync::Arc;

use serde_json::Value;
use uncut_compat::json::{self, Object};
use uncut_model::{
    Frame, Id, Item, JsonField, Media, MediaKind, Op, Project, Sequence, Track, TrackRole,
};

use super::EditError;
use super::loops::SharedLoops;
use super::trail::Trail;
use crate::source::known_length;

/// Why the ops of an edit stop.
pub(super) enum Halt {
    Refused(EditError),
    /// An op needs a value that an earlier op made unreadable. The validator says what is wrong.
    Unread,
}

impl Halt {
    pub fn into_message(self) -> String {
        match self {
            Self::Refused(error) => error.message,
            Self::Unread => "an item can't be read".to_owned(),
        }
    }
}

impl From<EditError> for Halt {
    fn from(error: EditError) -> Self {
        Self::Refused(error)
    }
}

pub(super) fn refuse<T>(message: String) -> Result<T, Halt> {
    Err(EditError::new(message).into())
}

/// A part of the project while an edit runs. Values its type can't hold stay as they were sent: a
/// later op may still put them right, and only the result of the whole edit is judged.
#[derive(Clone, Debug)]
pub(super) enum Part<T> {
    Read(Arc<T>),
    Unread(Box<Object>),
}

/// Keys that would reach an object's prototype in the TypeScript app.
const UNSAFE_KEYS: [&str; 3] = ["__proto__", "constructor", "prototype"];

pub(super) fn refuse_unsafe_keys(set: &Object) -> Result<(), Halt> {
    let mut keys = set.keys();
    match keys.find(|key| UNSAFE_KEYS.contains(&key.as_str())) {
        Some(key) => refuse(format!("\"{key}\" can't be set")),
        None => Ok(()),
    }
}

/// Sets fields. A null removes one.
pub(super) fn merge_into(object: &mut Object, set: &Object) {
    for (key, value) in set {
        if value.is_null() {
            object.shift_remove(key);
        } else {
            json::insert(object, key, value.clone());
        }
    }
}

impl<T: JsonField + Clone> Part<T> {
    pub fn new(object: Object) -> Self {
        match T::from_value(Value::Object(object.clone())) {
            Ok(value) => Self::Read(Arc::new(value)),
            Err(_) => Self::Unread(Box::new(object)),
        }
    }

    pub fn read(&self) -> Result<&Arc<T>, Halt> {
        match self {
            Self::Read(value) => Ok(value),
            Self::Unread(_) => Err(Halt::Unread),
        }
    }

    pub fn edit(&mut self) -> Result<&mut T, Halt> {
        match self {
            Self::Read(value) => Ok(Arc::make_mut(value)),
            Self::Unread(_) => Err(Halt::Unread),
        }
    }

    pub fn object(&self) -> Object {
        match self {
            Self::Read(value) => match value.to_value() {
                Value::Object(object) => object,
                _ => Object::new(),
            },
            Self::Unread(object) => Object::clone(object),
        }
    }

    pub fn merge(&mut self, set: &Object) -> Result<(), Halt> {
        refuse_unsafe_keys(set)?;
        let mut object = self.object();
        merge_into(&mut object, set);
        *self = Self::new(object);
        Ok(())
    }
}

fn text_of<'a>(object: &'a Object, key: &str) -> Option<&'a str> {
    object.get(key)?.as_str()
}

fn is_set(object: &Object, key: &str) -> bool {
    object.get(key).is_some_and(json::is_truthy)
}

impl Part<Item> {
    pub fn id(&self) -> &str {
        match self {
            Self::Read(item) => &item.id,
            Self::Unread(object) => text_of(object, "id").unwrap_or_default(),
        }
    }

    /// `merge` for an item, which may start nowhere: JSON has no NaN.
    pub fn set_fields(&mut self, set: &Object) -> Result<(), Halt> {
        let starts_nowhere =
            matches!(self, Self::Read(item) if item.start.is_some_and(f64::is_nan));
        if !starts_nowhere || set.contains_key("start") {
            return self.merge(set);
        }
        self.edit()?.start = None;
        self.merge(set)?;
        self.edit()?.start = Some(f64::NAN);
        Ok(())
    }

    pub fn is_locked(&self) -> bool {
        match self {
            Self::Read(item) => item.locked == Some(true),
            Self::Unread(object) => is_set(object, "locked"),
        }
    }

    /// The sequence it plays.
    pub fn sequence(&self) -> Option<&str> {
        self.reference("sequence", |item| &item.sequence)
    }

    pub fn link(&self) -> Option<&str> {
        self.reference("link", |item| &item.link)
    }

    /// The item it follows, in an old project.
    pub fn linked_to(&self) -> Option<&str> {
        self.reference("linkedTo", |item| &item.linked_to)
    }

    fn reference(&self, key: &str, read: fn(&Item) -> &Option<Id>) -> Option<&str> {
        let id = match self {
            Self::Read(item) => read(item).as_deref(),
            Self::Unread(object) => text_of(object, key),
        };
        id.filter(|id| !id.is_empty())
    }
}

impl Part<Media> {
    pub fn id(&self) -> &str {
        match self {
            Self::Read(media) => &media.id,
            Self::Unread(object) => text_of(object, "id").unwrap_or_default(),
        }
    }

    /// How long it is, when that is known.
    pub fn length(&self) -> Option<Frame> {
        match self {
            Self::Read(media) => known_length(media),
            Self::Unread(_) => None,
        }
    }

    pub fn is_image(&self) -> bool {
        match self {
            Self::Read(media) => media.kind == MediaKind::Image,
            Self::Unread(object) => text_of(object, "kind") == Some(MediaKind::Image.as_str()),
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct DraftTrack {
    /// The track without its items.
    pub fields: Part<Track>,
    pub items: Vec<Part<Item>>,
    before: Option<TrackBefore>,
}

/// What a track was, to share it when nothing has changed.
#[derive(Clone, Debug)]
struct TrackBefore {
    track: Arc<Track>,
    fields: Arc<Track>,
}

impl DraftTrack {
    pub fn of(track: &Arc<Track>) -> Self {
        let fields = Arc::new(track.without_items());
        Self {
            fields: Part::Read(Arc::clone(&fields)),
            items: track.items.iter().cloned().map(Part::Read).collect(),
            before: Some(TrackBefore {
                track: Arc::clone(track),
                fields,
            }),
        }
    }

    /// Without `items` it is an empty track.
    pub fn read(mut object: Object) -> Self {
        if !object.contains_key("items") {
            object.insert("items".to_owned(), Value::Array(Vec::new()));
        }
        let items = take_parts(&mut object, "items");
        Self {
            fields: Part::new(object),
            items: items.into_iter().map(Part::new).collect(),
            before: None,
        }
    }

    pub fn id(&self) -> &str {
        match &self.fields {
            Part::Read(track) => &track.id,
            Part::Unread(object) => text_of(object, "id").unwrap_or_default(),
        }
    }

    pub fn name(&self) -> &str {
        match &self.fields {
            Part::Read(track) => &track.name,
            Part::Unread(object) => text_of(object, "name").unwrap_or(self.id()),
        }
    }

    pub fn is_main(&self) -> bool {
        match &self.fields {
            Part::Read(track) => track.is_main(),
            Part::Unread(object) => text_of(object, "role") == Some(TrackRole::Main.as_str()),
        }
    }

    pub fn is_locked(&self) -> bool {
        match &self.fields {
            Part::Read(track) => track.locked == Some(true),
            Part::Unread(object) => is_set(object, "locked"),
        }
    }

    pub fn track(&self) -> Result<Arc<Track>, Halt> {
        let items = self.items.iter().map(|item| item.read().cloned());
        let items: Vec<_> = items.collect::<Result<_, _>>()?;
        let fields = self.fields.read()?;
        if let Some(before) = &self.before
            && Arc::ptr_eq(fields, &before.fields)
            && are_same(&items, &before.track.items)
        {
            return Ok(Arc::clone(&before.track));
        }
        Ok(Arc::new(Track {
            items,
            ..Track::clone(fields)
        }))
    }

    fn to_value(&self) -> Value {
        let mut object = self.fields.object();
        let items = self.items.iter().map(|item| Value::Object(item.object()));
        put_parts(&mut object, "items", items.collect());
        Value::Object(object)
    }
}

fn are_same<T>(now: &[Arc<T>], before: &[Arc<T>]) -> bool {
    let mut pairs = now.iter().zip(before);
    now.len() == before.len() && pairs.all(|(now, before)| Arc::ptr_eq(now, before))
}

#[derive(Clone, Debug)]
pub(super) struct DraftSequence {
    /// The sequence without its tracks.
    fields: Part<Sequence>,
    pub tracks: Vec<DraftTrack>,
    /// What it was, to share it when nothing has changed.
    before: Option<Arc<Sequence>>,
}

impl DraftSequence {
    pub fn of(sequence: &Arc<Sequence>) -> Self {
        let fields = Sequence {
            tracks: Vec::new(),
            ..Sequence::clone(sequence)
        };
        Self {
            fields: Part::Read(Arc::new(fields)),
            tracks: sequence.tracks.iter().map(DraftTrack::of).collect(),
            before: Some(Arc::clone(sequence)),
        }
    }

    pub fn id(&self) -> &str {
        match &self.fields {
            Part::Read(sequence) => &sequence.id,
            Part::Unread(object) => text_of(object, "id").unwrap_or_default(),
        }
    }

    fn read(mut object: Object) -> Self {
        let tracks = take_parts(&mut object, "tracks");
        Self {
            fields: Part::new(object),
            tracks: tracks.into_iter().map(DraftTrack::read).collect(),
            before: None,
        }
    }

    pub fn finished_tracks(&self) -> Result<Vec<Arc<Track>>, Halt> {
        self.tracks.iter().map(DraftTrack::track).collect()
    }

    fn sequence(&self) -> Result<Arc<Sequence>, Halt> {
        let tracks = self.finished_tracks()?;
        if let Some(before) = &self.before
            && are_same(&tracks, &before.tracks)
        {
            return Ok(Arc::clone(before));
        }
        Ok(Arc::new(Sequence {
            tracks,
            ..Sequence::clone(self.fields.read()?)
        }))
    }

    fn to_value(&self) -> Value {
        let mut object = self.fields.object();
        let tracks = self.tracks.iter().map(DraftTrack::to_value);
        put_parts(&mut object, "tracks", tracks.collect());
        Value::Object(object)
    }
}

/// The project while an edit runs.
#[derive(Clone, Debug)]
pub(super) struct Draft {
    /// The project without its media, tracks and sequences.
    pub fields: Part<Project>,
    pub media: Vec<Part<Media>>,
    pub tracks: Vec<DraftTrack>,
    pub sequences: Vec<DraftSequence>,
    pub loops: SharedLoops,
    pub trail: Trail,
}

impl Draft {
    pub fn of(project: &Project) -> Self {
        let fields = Project {
            media: Vec::new(),
            tracks: Vec::new(),
            sequences: project.sequences.as_ref().map(|_| Vec::new()),
            ..project.clone()
        };
        let sequences = project.sequences.iter().flatten();
        Self {
            fields: Part::Read(Arc::new(fields)),
            media: project.media.iter().cloned().map(Part::Read).collect(),
            tracks: project.tracks.iter().map(DraftTrack::of).collect(),
            sequences: sequences.map(DraftSequence::of).collect(),
            loops: SharedLoops::default(),
            trail: Trail::default(),
        }
    }

    pub fn read(value: &Value) -> Self {
        let mut object = value.as_object().cloned().unwrap_or_default();
        let media = take_parts(&mut object, "media");
        let tracks = take_parts(&mut object, "tracks");
        let sequences = take_parts(&mut object, "sequences");
        Self {
            fields: Part::new(object),
            media: media.into_iter().map(Part::new).collect(),
            tracks: tracks.into_iter().map(DraftTrack::read).collect(),
            sequences: sequences.into_iter().map(DraftSequence::read).collect(),
            loops: SharedLoops::default(),
            trail: Trail::default(),
        }
    }

    pub fn apply_all(&mut self, ops: &[Op]) -> Result<(), Halt> {
        for op in ops {
            self.trail.before(op);
            self.apply(op)?;
        }
        if !self.loops.is_empty() {
            self.settle_loops();
        }
        Ok(())
    }

    fn settle_loops(&mut self) {
        let sequences = self.sequences.iter_mut();
        let nested = sequences.flat_map(|sequence| &mut sequence.tracks);
        for track in self.tracks.iter_mut().chain(nested) {
            for item in &mut track.items {
                self.loops.settle(item);
            }
        }
    }

    /// The project, or its JSON when a part of it can't be read.
    pub fn finish(self) -> Result<Project, Value> {
        self.project().map_err(|_| self.to_value())
    }

    fn project(&self) -> Result<Project, Halt> {
        let mut project = Project::clone(self.fields.read()?);
        let media = self.media.iter().map(|media| media.read().cloned());
        project.media = media.collect::<Result<_, _>>()?;
        let tracks = self.tracks.iter().map(DraftTrack::track);
        project.tracks = tracks.collect::<Result<_, _>>()?;
        if project.sequences.is_some() {
            let sequences = self.sequences.iter().map(DraftSequence::sequence);
            project.sequences = Some(sequences.collect::<Result<_, _>>()?);
        }
        Ok(project)
    }

    pub fn to_value(&self) -> Value {
        let mut object = self.fields.object();
        let media = self
            .media
            .iter()
            .map(|media| Value::Object(media.object()))
            .collect();
        put_parts(&mut object, "media", media);
        let tracks = self.tracks.iter().map(DraftTrack::to_value).collect();
        put_parts(&mut object, "tracks", tracks);
        let sequences = self.sequences.iter().map(DraftSequence::to_value).collect();
        put_parts(&mut object, "sequences", sequences);
        Value::Object(object)
    }
}

/// Takes the objects of a list out of their parent, and leaves an empty list. A list with anything
/// else in it, and what is no list at all, stays for the validator to name.
fn take_parts(object: &mut Object, key: &str) -> Vec<Object> {
    let Some(Value::Array(list)) = object.get_mut(key) else {
        return Vec::new();
    };
    if !list.iter().all(Value::is_object) {
        return Vec::new();
    }
    let parts = std::mem::take(list).into_iter();
    let parts = parts.filter_map(|part| match part {
        Value::Object(part) => Some(part),
        _ => None,
    });
    parts.collect()
}

fn put_parts(object: &mut Object, key: &str, parts: Vec<Value>) {
    if let Some(Value::Array(list)) = object.get_mut(key)
        && list.is_empty()
    {
        *list = parts;
    }
}
