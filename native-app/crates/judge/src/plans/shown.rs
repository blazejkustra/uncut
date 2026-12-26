//! What the planners answer, with the names the TypeScript app gives it.

use anyhow::Result;
use serde_json::{Map, Value, json};
use uncut_compat::json::number;
use uncut_core::plan::{
    Added, AddedText, Detached, Fitted, GroupMove, ManyPlan, MediaRemoval, Move, Pasted, Plan,
    Planned, PutOnMain, Replaced, Retime, Shifted, SnappedFrame, Split, Trim,
};
use uncut_model::Frame;

use super::done;
use super::input::Gesture;

/// A plan and the fields that come with it.
pub trait Shown {
    fn into_parts(self) -> (Plan, Vec<(&'static str, Value)>);
}

pub fn show<T: Shown>(gesture: &Gesture, planned: Planned<T>) -> Result<Value> {
    match planned {
        Ok(shown) => {
            let (plan, fields) = shown.into_parts();
            done::plan(gesture, &plan, fields_of(fields))
        }
        Err(problem) => Ok(json!({ "problem": problem })),
    }
}

/// Fields without the empty ones, as the TypeScript app leaves them out.
fn fields_of(fields: Vec<(&'static str, Value)>) -> Map<String, Value> {
    let filled = fields.into_iter().filter(|(_, value)| !value.is_null());
    filled.map(|(key, value)| (key.to_owned(), value)).collect()
}

pub fn frame(frame: Option<Frame>) -> Value {
    frame.map_or(Value::Null, number)
}

pub fn snapped(snapped: SnappedFrame) -> Value {
    let fields = vec![
        ("frame", number(snapped.frame)),
        ("snapAt", frame(snapped.snap_at)),
    ];
    Value::Object(fields_of(fields))
}

impl Shown for Plan {
    fn into_parts(self) -> (Plan, Vec<(&'static str, Value)>) {
        (self, Vec::new())
    }
}

/// A plan with one more field.
impl<T: Shown> Shown for (T, &'static str, Value) {
    fn into_parts(self) -> (Plan, Vec<(&'static str, Value)>) {
        let (plan, mut fields) = self.0.into_parts();
        fields.push((self.1, self.2));
        (plan, fields)
    }
}

impl Shown for Move {
    fn into_parts(self) -> (Plan, Vec<(&'static str, Value)>) {
        let fields = vec![
            ("track", self.track.into()),
            ("start", number(self.start)),
            ("index", self.index.into()),
            ("snapAt", frame(self.snap_at)),
        ];
        (self.plan, fields)
    }
}

impl Shown for GroupMove {
    fn into_parts(self) -> (Plan, Vec<(&'static str, Value)>) {
        let fields = vec![
            ("delta", number(self.shift)),
            ("snapAt", frame(self.snap_at)),
        ];
        (self.plan, fields)
    }
}

impl Shown for Trim {
    fn into_parts(self) -> (Plan, Vec<(&'static str, Value)>) {
        let fields = vec![
            ("start", number(self.start)),
            ("duration", number(self.duration)),
            ("snapAt", frame(self.snap_at)),
        ];
        (self.plan, fields)
    }
}

impl Shown for Shifted {
    fn into_parts(self) -> (Plan, Vec<(&'static str, Value)>) {
        let fields = vec![("at", number(self.at)), ("tip", self.tip.into())];
        (self.plan, fields)
    }
}

impl Shown for Split {
    fn into_parts(self) -> (Plan, Vec<(&'static str, Value)>) {
        (self.plan, vec![("newIds", self.new_ids.into())])
    }
}

impl Shown for Pasted {
    fn into_parts(self) -> (Plan, Vec<(&'static str, Value)>) {
        (self.plan, vec![("ids", self.items.into())])
    }
}

impl Shown for ManyPlan {
    fn into_parts(self) -> (Plan, Vec<(&'static str, Value)>) {
        (self.plan, vec![("ids", self.items.into())])
    }
}

impl Shown for Retime {
    fn into_parts(self) -> (Plan, Vec<(&'static str, Value)>) {
        (self.plan, vec![("duration", number(self.duration))])
    }
}

impl Shown for Detached {
    fn into_parts(self) -> (Plan, Vec<(&'static str, Value)>) {
        let fields = vec![("itemId", self.item.into()), ("trackId", self.track.into())];
        (self.plan, fields)
    }
}

impl Shown for PutOnMain {
    fn into_parts(self) -> (Plan, Vec<(&'static str, Value)>) {
        let fields = vec![
            ("itemId", self.item.into()),
            ("index", self.index.into()),
            ("linked", self.linked.into()),
        ];
        (self.plan, fields)
    }
}

impl Shown for Replaced {
    fn into_parts(self) -> (Plan, Vec<(&'static str, Value)>) {
        (self.plan, vec![("piece", self.piece.into())])
    }
}

impl Shown for Added {
    fn into_parts(self) -> (Plan, Vec<(&'static str, Value)>) {
        let fields = vec![("itemId", self.item.into()), ("start", number(self.start))];
        (self.plan, fields)
    }
}

impl Shown for AddedText {
    fn into_parts(self) -> (Plan, Vec<(&'static str, Value)>) {
        (self.added, "show", frame(self.show)).into_parts()
    }
}

impl Shown for MediaRemoval {
    fn into_parts(self) -> (Plan, Vec<(&'static str, Value)>) {
        (self.plan, vec![("items", self.items.into())])
    }
}

impl Shown for Fitted {
    fn into_parts(self) -> (Plan, Vec<(&'static str, Value)>) {
        (self.plan, vec![("mode", self.mode.as_str().into())])
    }
}
