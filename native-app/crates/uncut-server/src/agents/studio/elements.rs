//! The scripts of graphics: whether they can be drawn, and their parts on the timeline.

use std::sync::Arc;

use serde_json::{Map, Value, json};
use uncut_agent::hosts::{Edit, GraphicChecker, GraphicReport};
use uncut_compat::json::{number, stringify};
use uncut_core::Layout;
use uncut_core::edit::graphic_frame;
use uncut_model::{Id, Item, JsonField, Object};
use uncut_protocol::Answer;
use uncut_script::{
    ElementChange, ElementKind, FoundElements, GraphicElement, element_span, item_frame_of,
    plan_element_changes,
};

use super::Studio;

const LONGEST_TEXT: usize = 120;

impl GraphicChecker for Studio {
    fn check(&self, edit: Edit, file: String) -> Answer<GraphicReport> {
        self.work(move |bench, _| {
            let inspector = bench.inspector(&edit);
            let study = match inspector.try_out(&edit.project, &file) {
                Ok(study) => study,
                Err(problem) => {
                    return Ok(GraphicReport {
                        problem: Some(problem),
                        ..GraphicReport::default()
                    });
                }
            };
            let fonts = study.fonts.into_iter();
            let elements = study.elements.elements.into_iter();
            Ok(GraphicReport {
                problem: None,
                missing_fonts: fonts.filter(|font| !inspector.has_font(font)).collect(),
                elements: elements.map(|element| element.key).collect(),
            })
        })
    }

    fn missing_fonts(&self, edit: Edit, families: Vec<String>) -> Answer<Vec<String>> {
        self.work(move |bench, _| {
            let inspector = bench.inspector(&edit);
            let families = families.into_iter();
            Ok(families
                .filter(|family| !inspector.has_font(family))
                .collect())
        })
    }

    fn elements(&self, edit: Edit, item: Id) -> Answer<Value> {
        self.work(move |bench, _| {
            let placed = Placed::find(&edit, &item)?;
            let found = bench.inspector(&edit).elements(&edit.project, &placed.item);
            Ok(placed.told(&edit, &found?))
        })
    }

    fn change_elements(
        &self,
        edit: Edit,
        item: Id,
        changes: Vec<Map<String, Value>>,
    ) -> Answer<Value> {
        self.work(move |bench, _| {
            let placed = Placed::find(&edit, &item)?;
            let found = bench.inspector(&edit).elements(&edit.project, &placed.item);
            placed.planned(&found?, &changes, edit.project.canvas.fps)
        })
    }
}

/// A graphic and the frame it starts on.
struct Placed {
    item: Arc<Item>,
    start: f64,
}

impl Placed {
    fn find(edit: &Edit, id: &str) -> Result<Self, String> {
        let tracks = &edit.project.tracks;
        let layout = Layout::new(tracks);
        let found = tracks.iter().enumerate().find_map(|(track, own)| {
            let index = own.items.iter().position(|item| item.id == id)?;
            Some(Self {
                item: Arc::clone(&own.items[index]),
                start: layout.starts(track)[index],
            })
        });
        found.ok_or_else(|| format!("There's no graphic item {id}; project_read lists the items."))
    }

    fn told(&self, edit: &Edit, found: &FoundElements) -> Value {
        let item = &self.item;
        let mut told = json!({ "item": item.id, "src": item.src, "revision": edit.revision });
        if let Some(reason) = found.reason {
            told["reason"] = reason.into();
        }
        let elements = found.elements.iter();
        told["elements"] = elements.map(|element| self.row(element)).collect();
        told
    }

    fn row(&self, element: &GraphicElement) -> Value {
        let edits = self.item.elements.as_ref();
        let edit = edits.and_then(|edits| edits.get(&element.key));
        let [start, end] = element_span(element, edit)
            .map(|frame| number(self.start + item_frame_of(&self.item, frame)));
        let mut row = json!({
            "element": element.key,
            "name": element.name,
            "kind": kind_text(element.kind),
        });
        if let Some(parent) = &element.parent {
            row["insideOf"] = parent.as_str().into();
        }
        row["start"] = start;
        row["end"] = end;
        row["timing"] = if element.is_declared {
            "declared"
        } else {
            "measured"
        }
        .into();
        if let Some(text) = element.text.as_ref().filter(|text| !text.is_empty()) {
            row["text"] = text.chars().take(LONGEST_TEXT).collect::<String>().into();
        }
        if element.is_plain {
            row["textEditable"] = true.into();
        }
        if let Some(edit) = edit {
            row["edit"] = edit.to_value();
        }
        row
    }

    fn planned(
        &self,
        found: &FoundElements,
        changes: &[Map<String, Value>],
        fps: f64,
    ) -> Result<Value, String> {
        let item = &self.item;
        if found.elements.is_empty() {
            let reason = found.reason.unwrap_or("This graphic has no elements.");
            return Err(reason.to_owned());
        }
        let mut planned = Vec::new();
        for change in changes {
            let asked = change.get("element").unwrap_or(&Value::Null);
            let mut elements = found.elements.iter();
            let element = elements.find(|element| *asked == element.key);
            let element = element.ok_or_else(|| {
                let asked = stringify(asked);
                format!(
                    "{} has no element {asked}; graphic_elements lists them.",
                    item.id
                )
            })?;
            if change.get("text").is_some_and(Value::is_string) && !element.is_plain {
                return Err(format!(
                    "{} holds more than text, so a new text would wipe what's inside it. Change the text of the elements inside it, or write a new graphic.",
                    element.key
                ));
            }
            planned.push(ElementChange {
                element,
                set: self.in_own_frames(change),
            });
        }
        Ok(plan_element_changes(item, &found.elements, &planned, fps).to_value())
    }

    /// A change with its times in the graphic's frames instead of the timeline's.
    fn in_own_frames(&self, change: &Map<String, Value>) -> Object {
        let mut set = change.clone();
        set.shift_remove("element");
        for (asked, own) in [("start", "in"), ("end", "out")] {
            let frame = set.shift_remove(asked).and_then(|frame| frame.as_f64());
            if let Some(frame) = frame {
                let own_frame = graphic_frame(&self.item, frame - self.start);
                set.insert(own.to_owned(), number(own_frame));
            }
        }
        set
    }
}

fn kind_text(kind: ElementKind) -> &'static str {
    match kind {
        ElementKind::Text => "text",
        ElementKind::Image => "image",
        ElementKind::Drawing => "drawing",
        ElementKind::Box => "box",
    }
}
