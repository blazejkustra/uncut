use serde_json::Value;
use uncut_compat::json;
use uncut_model::{AddTrack, InsertItem, MoveItem, Object, Op, TrackKind, UpdateItem, UpdateTrack};

/// The fields of an item, a track or a media, in the order they are written.
#[derive(Clone, Debug, Default)]
pub(crate) struct Fields(Object);

impl Fields {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn value(mut self, key: &str, value: Value) -> Self {
        json::insert(&mut self.0, key, value);
        self
    }

    pub fn number(self, key: &str, number: f64) -> Self {
        self.value(key, json::number(number))
    }

    pub fn text(self, key: &str, text: &str) -> Self {
        self.value(key, Value::from(text))
    }

    /// An empty list takes the field away.
    pub fn list_or_null(self, key: &str, list: Value) -> Self {
        let is_empty = list.as_array().is_none_or(Vec::is_empty);
        self.value(key, if is_empty { Value::Null } else { list })
    }

    pub fn flag(self, key: &str, flag: bool) -> Self {
        self.value(key, Value::from(flag))
    }

    pub fn null(self, key: &str) -> Self {
        self.value(key, Value::Null)
    }

    /// The number, or null, which removes the field, when it isn't above 0.
    pub fn positive(self, key: &str, number: f64) -> Self {
        if number > 0.0 {
            self.number(key, number)
        } else {
            self.null(key)
        }
    }

    pub fn and(mut self, more: Self) -> Self {
        self.0.extend(more.0);
        self
    }

    /// More fields when `condition` holds.
    pub fn when(self, condition: bool, more: impl FnOnce(Self) -> Self) -> Self {
        if condition { more(self) } else { self }
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn into_object(self) -> Object {
        self.0
    }

    pub fn into_value(self) -> Value {
        Value::Object(self.0)
    }

    pub fn update(self, item: &str) -> Op {
        UpdateItem::new(item.to_owned(), self.0).into()
    }

    pub fn update_track(self, track: &str) -> Op {
        UpdateTrack::new(track.to_owned(), self.0).into()
    }

    pub fn insert_on(self, track: &str) -> Op {
        InsertItem::new(track.to_owned(), self.0).into()
    }

    pub fn insert_at(self, track: &str, index: usize) -> Op {
        let op = InsertItem {
            index: Some(index as f64),
            ..InsertItem::new(track.to_owned(), self.0)
        };
        op.into()
    }
}

/// A track that an edit adds.
#[derive(Clone, Debug)]
pub(crate) struct NewTrack {
    pub id: String,
    pub kind: TrackKind,
    pub name: String,
}

impl NewTrack {
    fn fields(&self) -> Fields {
        Fields::new()
            .text("id", &self.id)
            .text("kind", &self.kind.to_string())
            .text("name", &self.name)
    }

    pub fn at(&self, index: usize) -> Op {
        let op = AddTrack {
            index: Some(index as f64),
            ..AddTrack::new(self.fields().into_object())
        };
        op.into()
    }

    pub fn last(&self) -> Op {
        AddTrack::new(self.fields().into_object()).into()
    }
}

/// Moves an item in time, and to `track` when that is another one.
pub(crate) fn move_to(item: &str, track: Option<&str>, start: f64) -> Op {
    let op = MoveItem {
        track: track.map(str::to_owned),
        start: Some(start),
        ..MoveItem::new(item.to_owned())
    };
    op.into()
}

pub(crate) fn move_to_slot(item: &str, track: Option<&str>, index: usize) -> Op {
    let op = MoveItem {
        track: track.map(str::to_owned),
        index: Some(index as f64),
        ..MoveItem::new(item.to_owned())
    };
    op.into()
}
