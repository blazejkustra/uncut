use serde_json::Value;
use uncut_compat::json::Object;

use crate::fields::{FieldError, JsonField, json_struct, json_texts, read_required};
use crate::project::{Frame, Id};

json_texts! { Edge: "start or end" {
    Start = "start",
    End = "end",
} }

json_struct! {
    /// `item` is as sent: only the project it leads to is checked.
    InsertItem {
        track: Id = "track",
        item: Object = "item",
        ;
        index: f64 = "index",
    }
}

json_struct! {
    /// A null in `set` removes the field.
    UpdateItem {
        item: Id = "item",
        set: Object = "set",
        ;
        solo: bool = "solo",
    }
}

json_struct! {
    /// A positive `frames` shortens the item.
    TrimItem {
        item: Id = "item",
        edge: Edge = "edge",
        frames: f64 = "frames",
        ;
        solo: bool = "solo",
    }
}

json_struct! {
    /// The same frames of the timeline show other frames of the media, later ones when positive.
    SlipItem {
        item: Id = "item",
        frames: f64 = "frames",
        ;
        solo: bool = "solo",
    }
}

json_struct! {
    /// The cut after `item` moves, later when positive. Nothing else does.
    RollEdit {
        item: Id = "item",
        frames: f64 = "frames",
        ;
    }
}

json_struct! { SplitItem {
    item: Id = "item",
    at: Frame = "at",
    new_id: Id = "newId",
    ;
    solo: bool = "solo",
} }

json_struct! { MoveItem {
    item: Id = "item",
    ;
    track: Id = "track",
    index: f64 = "index",
    start: Frame = "start",
    solo: bool = "solo",
} }

json_struct! { DeleteItem {
    item: Id = "item",
    ;
} }

json_struct! {
    /// `transition` is null to clear it.
    SetTransition {
        item: Id = "item",
        transition: Value = "transition",
        ;
    }
}

json_struct! {
    /// Neighbouring main items go into a new sequence, played by a new item in their place.
    NestItems {
        items: Vec<Id> = "items",
        sequence: Id = "sequence",
        item: Id = "item",
        ;
        name: String = "name",
    }
}

json_struct! { UnnestItem {
    item: Id = "item",
    ;
} }

json_struct! { EditSequence {
    sequence: Id = "sequence",
    ops: Vec<Op> = "ops",
    ;
} }

json_struct! { DeleteSequence {
    sequence: Id = "sequence",
    ;
} }

json_struct! { AddTrack {
    track: Object = "track",
    ;
    index: f64 = "index",
} }

json_struct! { UpdateTrack {
    track: Id = "track",
    set: Object = "set",
    ;
} }

json_struct! { DeleteTrack {
    track: Id = "track",
    ;
} }

json_struct! { AddMedia {
    media: Object = "media",
    ;
} }

json_struct! { UpdateMedia {
    media: Id = "media",
    set: Object = "set",
    ;
} }

json_struct! {
    /// The file stays on the disk.
    DeleteMedia {
        media: Id = "media",
        ;
    }
}

json_struct! { UpdateProject {
    set: Object = "set",
    ;
} }

json_struct! { ResolveReviewNotes {
    notes: Vec<Id> = "notes",
    ;
    resolved: bool = "resolved",
} }

macro_rules! ops {
    ($($variant:ident = $name:literal,)*) => {
        /// One change to a project. Read it with `from_value` after `validate_ops`.
        #[derive(Clone, Debug, PartialEq)]
        pub enum Op {
            $($variant($variant),)*
        }

        impl Op {
            pub const NAMES: &'static [&'static str] = &[$($name,)*];

            pub fn name(&self) -> &'static str {
                match self {
                    $(Self::$variant(_) => $name,)*
                }
            }

            fn fields(&self) -> Value {
                match self {
                    $(Self::$variant(op) => op.to_value(),)*
                }
            }

            fn read(name: &str, fields: Value) -> Result<Self, FieldError> {
                match name {
                    $($name => $variant::from_value(fields).map(Self::$variant),)*
                    _ => Err(FieldError::new("the name of an op").under("op")),
                }
            }
        }

        $(impl From<$variant> for Op {
            fn from(op: $variant) -> Self {
                Self::$variant(op)
            }
        })*
    };
}

ops! {
    InsertItem = "insert_item",
    UpdateItem = "update_item",
    TrimItem = "trim_item",
    SlipItem = "slip_item",
    RollEdit = "roll_edit",
    SplitItem = "split_item",
    MoveItem = "move_item",
    DeleteItem = "delete_item",
    SetTransition = "set_transition",
    NestItems = "nest_items",
    UnnestItem = "unnest_item",
    EditSequence = "edit_sequence",
    DeleteSequence = "delete_sequence",
    AddTrack = "add_track",
    UpdateTrack = "update_track",
    DeleteTrack = "delete_track",
    AddMedia = "add_media",
    UpdateMedia = "update_media",
    DeleteMedia = "delete_media",
    UpdateProject = "update_project",
    ResolveReviewNotes = "resolve_review_notes",
}

impl JsonField for Op {
    fn from_value(value: Value) -> Result<Self, FieldError> {
        let mut object = Object::from_value(value)?;
        let name: String = read_required(&mut object, "op")?;
        Self::read(&name, Value::Object(object))
    }

    fn to_value(&self) -> Value {
        let mut object = Object::new();
        object.insert("op".to_string(), Value::from(self.name()));
        if let Value::Object(fields) = self.fields() {
            object.extend(fields);
        }
        Value::Object(object)
    }
}
