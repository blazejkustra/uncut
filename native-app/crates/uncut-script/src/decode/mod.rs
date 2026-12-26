//! Turns what a script returned into drawing nodes, and names what is wrong with it.

mod fields;
mod node;
mod text;
mod value;

use std::sync::Arc;

use rquickjs::{Ctx, Value};
use uncut_scene::{Node, PictureRef, Resolver, TextNode};

use crate::error::{Fault, Read, fault};
use crate::script::Surroundings;
use fields::{Names, Props, described};
use node::Kind;
use text::Moves;

const MOST_NODES: usize = 20_000;
/// Of lists within lists and children within children.
const DEEPEST: usize = 64;

/// A named part of a graphic, which people can select and change.
#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    pub id: Arc<str>,
    pub name: Option<Arc<str>>,
    /// The function that made it, such as `text`.
    pub kind: &'static str,
    /// When it comes and goes, where the script says so.
    pub at: Option<f64>,
    pub out: Option<f64>,
}

/// Reads the nodes of one moment.
pub(crate) struct Decoder<'a, 'js> {
    ctx: Ctx<'js>,
    names: Names<'js>,
    around: &'a Surroundings,
    resolver: &'a mut Resolver,
    seconds: f64,
    duration: f64,
    pub elements: Vec<Element>,
    count: usize,
    depth: usize,
}

/// A node, and whether it is on screen at that moment.
struct Found {
    node: Node,
    is_there: bool,
}

impl<'a, 'js> Decoder<'a, 'js> {
    pub fn new(
        ctx: &Ctx<'js>,
        around: &'a Surroundings,
        resolver: &'a mut Resolver,
        (seconds, duration): (f64, f64),
    ) -> rquickjs::Result<Self> {
        Ok(Self {
            ctx: ctx.clone(),
            names: Names::new(ctx)?,
            around,
            resolver,
            seconds,
            duration,
            elements: Vec::new(),
            count: 0,
            depth: 0,
        })
    }

    pub fn nodes(&mut self, value: &Value<'js>) -> Read<Vec<Node>> {
        let found = self.found(value)?;
        let there = found.into_iter().filter(|found| found.is_there);
        Ok(there.map(|found| found.node).collect())
    }

    fn found(&mut self, value: &Value<'js>) -> Read<Vec<Found>> {
        let mut found = Vec::new();
        self.gather(value, &mut found)?;
        Ok(found)
    }

    /// Lists may hold lists. `null`, `undefined` and `false` stand for nothing.
    fn gather(&mut self, value: &Value<'js>, found: &mut Vec<Found>) -> Read<()> {
        if value.is_undefined() || value.is_null() || value.as_bool() == Some(false) {
            return Ok(());
        }
        let Some(list) = value.as_array() else {
            return fault(format!(
                "expected a node, such as rect({{ w: 100, h: 100 }}), got {}",
                described(value)
            ));
        };
        self.depth += 1;
        if self.depth > DEEPEST {
            return fault(format!("the nodes are more than {DEEPEST} deep"));
        }
        let first: Value = list.get(0)?;
        match first.as_int().and_then(Kind::numbered) {
            Some(kind) => found.push(self.node(kind, value)?),
            None => {
                for index in 0..list.len() {
                    self.gather(&list.get(index)?, found)?;
                }
            }
        }
        self.depth -= 1;
        Ok(())
    }

    fn node(&mut self, kind: Kind, value: &Value<'js>) -> Read<Found> {
        self.count += 1;
        if self.count > MOST_NODES {
            return fault(format!("more than {MOST_NODES} nodes at one moment"));
        }
        let entry = |index| {
            let entry = value.as_array().map(|made| made.get::<Value>(index));
            entry.unwrap_or_else(|| Ok(Value::new_undefined(self.ctx.clone())))
        };
        let (fields, children) = (entry(1)?, entry(2)?);
        let given = |value: Value<'js>| Some(value).filter(|value| !value.is_undefined());
        let moves = Moves {
            words: given(entry(3)?),
            chars: given(entry(4)?),
        };
        self.build(kind, &fields, &children, &moves)
            .map_err(|fault| fault.in_node(&label(kind, &fields)))
    }

    /// The text of a node that a script wants to measure.
    pub fn text(&mut self, value: &Value<'js>) -> Read<TextNode> {
        let Some(made) = value.as_array() else {
            return Err(text::missing_list(value));
        };
        let fields: Value = made.get(1)?;
        let own = Props::of(&fields, &self.names, &Kind::Text.fields())?;
        let width = text::width(&own)?;
        let moves = Moves {
            words: None,
            chars: None,
        };
        text::text_node(&own, width, &moves, &self.names)
    }

    /// The picture that a `src` names.
    fn picture(&self, name: &str) -> Read<PictureRef> {
        const LOGOS: [&str; 4] = ["logo", "logo-light", "logo-dark", "logo-mark"];
        if let Some(logo) = name.strip_prefix("brand:") {
            return if LOGOS.contains(&logo) {
                Ok(PictureRef::File(name.to_owned()))
            } else {
                fault(format!(
                    "{name:?} is unknown: use brand:{}",
                    LOGOS.join(", brand:")
                ))
            };
        }
        if self.around.media.contains(name) {
            return Ok(PictureRef::Media {
                id: name.to_owned(),
                seconds: 0.0,
            });
        }
        self.around
            .folder
            .path(name)
            .map_err(|error| Fault::new(format!("{error}. It takes a file there or a media id")))?;
        Ok(PictureRef::File(name.to_owned()))
    }
}

/// `text("title")`, by the id or the first letters of the text.
fn label(kind: Kind, fields: &Value) -> String {
    const MOST_SHOWN: usize = 24;
    let shown = ["id", "text"].into_iter().find_map(|field| {
        let value: Value = fields.as_object()?.get(field).ok()?;
        value.as_string()?.to_string_lossy().ok()
    });
    shown.map_or_else(
        || kind.name().to_owned(),
        |text| {
            let start: String = text.chars().take(MOST_SHOWN).collect();
            format!("{}({start:?})", kind.name())
        },
    )
}
