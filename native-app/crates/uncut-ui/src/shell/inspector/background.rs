//! A full background: one colour, or a gradient of two or three, with grain over it.

use gpui::{AnyElement, App, IntoElement as _, ParentElement as _, Styled as _, div, px};
use serde_json::{Value as Json, json};
use uncut_core::component::SOLID;

use super::rows::{Items, row};
use super::section::Section;
use crate::number::with_unit;
use crate::parts::{NumberField, Slider};
use crate::timeline::board::{Board, Clip};
use crate::timeline::plan::{Planned, for_all, one, set_item};
use crate::values::change;

const FILLS: [&str; 3] = ["One colour", "Linear gradient", "Radial gradient"];
/// A new gradient falls a little to the side. One that says nothing falls straight down.
const NEW_ANGLE: f64 = 160.0;
const USUAL_ANGLE: f64 = 180.0;

struct Stop {
    key: &'static str,
    usual: &'static str,
}

const START: Stop = Stop {
    key: "color",
    usual: "#0B1D3A",
};
const MIDDLE: Stop = Stop {
    key: "via",
    usual: "#2A1A4A",
};
const END: Stop = Stop {
    key: "to",
    usual: "#3B1E54",
};

struct Amount {
    key: &'static str,
    name: &'static str,
    ends: (f64, f64),
    usual: f64,
    unit: &'static str,
    /// How many of its units one is.
    part: f64,
}

const ANGLE: Amount = Amount {
    key: "angle",
    name: "Angle",
    ends: (0.0, 360.0),
    usual: USUAL_ANGLE,
    unit: "°",
    part: 1.0,
};
const GRAIN: Amount = Amount {
    key: "noise",
    name: "Grain",
    ends: (0.0, 100.0),
    usual: 0.0,
    unit: "%",
    part: 0.01,
};

fn prop<'a>(clip: &'a Clip, key: &str) -> Option<&'a Json> {
    clip.item.props.as_ref()?.get(key)
}

fn fill_of(clip: &Clip) -> usize {
    match prop(clip, END.key) {
        None => 0,
        Some(_) if prop(clip, "gradient") == Some(&json!("radial")) => 2,
        Some(_) => 1,
    }
}

/// A null takes a property away.
fn with_props(board: &Board, id: &str, new: &[(&str, Json)]) -> Planned {
    let clip = board.clip(id);
    let mut props = clip
        .and_then(|clip| clip.item.props.clone())
        .unwrap_or_default();
    for (key, value) in new {
        match value {
            Json::Null => props.shift_remove(*key),
            value => props.insert((*key).to_string(), value.clone()),
        };
    }
    set_item(board, id, one("props", props), "Change the background")
}

fn filled(board: &Board, id: &str, fill: usize) -> Planned {
    if fill == 0 {
        let gone = [END.key, MIDDLE.key, "gradient", ANGLE.key];
        return with_props(board, id, &gone.map(|key| (key, Json::Null)));
    }
    let clip = board.clip(id);
    let kept = |key| clip.and_then(|clip| prop(clip, key)).cloned();
    let end = kept(END.key).unwrap_or(END.usual.into());
    let (kind, angle) = match fill {
        1 => (
            Json::Null,
            kept(ANGLE.key).unwrap_or_else(|| json!(NEW_ANGLE)),
        ),
        _ => (json!("radial"), Json::Null),
    };
    let new = [(END.key, end), ("gradient", kind), (ANGLE.key, angle)];
    with_props(board, id, &new)
}

impl Items<'_> {
    pub fn are_backgrounds(&self) -> bool {
        let mut clips = self.ids.iter().filter_map(|id| self.board.clip(id));
        clips.all(|clip| clip.item.component.as_deref() == Some(SOLID))
    }

    pub fn background(&self) -> Section {
        let fill = fill_of(self.lead);
        let mut rows = vec![self.select("Fill", FILLS, |clip| Some(fill_of(clip)), filled)];
        if fill == 0 {
            rows.push(self.stop("Colour", &START));
        } else {
            rows.push(self.stop("Start", &START));
            rows.push(self.middle_switch());
            if prop(self.lead, MIDDLE.key).is_some() {
                rows.push(self.stop("Middle", &MIDDLE));
            }
            rows.push(self.stop("End", &END));
        }
        if fill == 1 {
            rows.push(self.amount(&ANGLE));
        }
        rows.push(self.amount(&GRAIN));
        Section::new("Background", rows)
    }

    fn middle_switch(&self) -> AnyElement {
        self.switch(
            "Middle colour",
            |clip| prop(clip, MIDDLE.key).is_some(),
            |board, id, is_on| {
                let colour = if is_on {
                    MIDDLE.usual.into()
                } else {
                    Json::Null
                };
                with_props(board, id, &[(MIDDLE.key, colour)])
            },
        )
    }

    fn stop(&self, name: &'static str, stop: &'static Stop) -> AnyElement {
        self.colour(
            name,
            |clip| {
                let own = prop(clip, stop.key).and_then(Json::as_str);
                own.unwrap_or(stop.usual).to_string()
            },
            |board, id, colour| with_props(board, id, &[(stop.key, colour.into())]),
        )
    }

    fn amount(&self, amount: &'static Amount) -> AnyElement {
        let read = |clip: &Clip| {
            let own = prop(clip, amount.key).and_then(Json::as_f64);
            own.map_or(amount.usual, |own| (own / amount.part).round())
        };
        let now = self.all(read);
        let shown = with_unit(now.first, 1.0, amount.unit);
        let set = || {
            let (models, ids) = (self.models.clone(), self.ids.clone());
            move |to, window: &mut gpui::Window, cx: &mut App| {
                let planned = |board: &Board, now: f64, _| {
                    let part = (now * amount.part * 100.0).round() / 100.0;
                    for_all(board, &ids, |board, id| {
                        with_props(board, id, &[(amount.key, json!(part))])
                    })
                };
                change(&models, to, planned, window, cx);
            }
        };
        let slider = Slider::new(
            format!("{}-slider", amount.key),
            amount.name,
            amount.ends,
            now.first,
            set(),
        );
        let slider = slider
            .step(1.0)
            .default_value(amount.usual)
            .shown(shown.clone())
            .width(110.0)
            .disabled(self.locked.is_some());
        let field = NumberField::new(amount.key, amount.name, now.first, shown, set())
            .range(amount.ends.0, amount.ends.1)
            .default_value(amount.usual)
            .mixed(!now.is_same)
            .without_label()
            .width(58.0)
            .disabled(self.locked.clone());
        let control = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(slider)
            .child(field);
        row(amount.name, control).into_any_element()
    }
}
