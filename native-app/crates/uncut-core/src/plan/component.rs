use std::collections::HashSet;

use serde_json::{Value, json};
use uncut_compat::json::number;
use uncut_compat::number::round;
use uncut_model::timeline::main_end;
use uncut_model::{Canvas, Frame, Id, Object, Op, TrackKind};

use super::background::Added;
use super::desk::Desk;
use super::device::{DEVICE_FRAME, usual_place};
use super::fields::{Fields, NewTrack};
use super::room::{free_name, is_free};
use super::{Plan, Planned};
use crate::arrange::{taken_ids, unique_id};
use crate::builtin::DRAWN_COMPONENTS;
use crate::clip_box::Size;
use crate::component::{is_mark, natural_size, usual_scale};
use crate::text::safe_margin;

const STICKER: &str = "component.sticker";
const OVERLAY: &str = "Overlay";

/// A component to add.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NewComponent {
    pub component: String,
    /// Over the manifest's.
    pub props: Object,
    /// Of a drawing among the stickers.
    pub name: Option<String>,
}

/// A scene script in the project's folder, to add as a graphic.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NewGraphic {
    pub src: String,
    pub name: String,
    pub props: Object,
    /// What the id of the item is made from.
    pub id_base: String,
}

const GRAPHIC_SECONDS: f64 = 3.0;

/// How long a new component lasts.
fn seconds_of(component: &str) -> f64 {
    match component.trim_start_matches("component.") {
        "sticker" => 2.0,
        "end-card" | "subscribe" | "social-button" | "callout" => 3.0,
        "countdown" | "lower-third" | "quote" | "checklist" => 5.0,
        _ => 4.0,
    }
}

impl NewComponent {
    fn manifest(&self) -> Option<&'static Value> {
        let mut manifests = DRAWN_COMPONENTS.iter();
        manifests.find(|manifest| manifest["id"] == self.component.as_str())
    }

    fn summary(&self, manifest: &Value) -> String {
        let emoji = self.props.get("emoji").and_then(Value::as_str);
        let what = match (emoji.filter(|emoji| !emoji.is_empty()), &self.name) {
            (Some(emoji), _) => format!("sticker {emoji}"),
            (None, Some(name)) => format!("sticker {}", name.to_lowercase()),
            (None, None) => manifest["name"].as_str().unwrap_or_default().to_lowercase(),
        };
        format!("Add {what}")
    }

    /// Its own size where that fits within the margins, placed by what it is. On a tall canvas what
    /// sits at the bottom stays clear of the buttons of the apps that show it.
    fn usual_box(&self, size: Size, canvas: &Canvas, margin: f64) -> [f64; 4] {
        let (width, height) = (canvas.width, canvas.height);
        let (across, down) = (width - 2.0 * margin, height - 2.0 * margin);
        let factor = f64::min(across / size.width, down / size.height).min(1.0);
        let (w, h) = (size.width * factor, size.height * factor);
        let lift = if height > width { height / 10.0 } else { 0.0 };
        let bottom = height - margin - lift - h;
        let middle = (width - w) / 2.0;
        match self.component.trim_start_matches("component.") {
            "lower-third" | "follow" => [margin, bottom, w, h],
            "subscribe" | "social-button" => [middle, bottom, w, h],
            "progress-bar" => [margin, bottom, across, h],
            "sticker" if !is_mark(&self.props) => [width - margin - w, margin, w, h],
            _ => [middle, (height - h) / 2.0, w, h],
        }
    }
}

impl Desk {
    /// Adds a component at the playhead, or with its middle where it was dropped on the canvas: over
    /// the footage and under the texts. One that fills the canvas joins the main track where that ends.
    pub fn add_component(
        &self,
        new: &NewComponent,
        playhead: Frame,
        dropped_at: Option<(f64, f64)>,
    ) -> Planned<Added> {
        let manifest = new
            .manifest()
            .ok_or("Uncut can't draw that component yet.")?;
        let start = playhead.floor().max(0.0);
        let duration = seconds_of(&new.component) * self.fps();
        if new.component == DEVICE_FRAME {
            return self.add_device_frame(start, round(duration), dropped_at);
        }
        let project = self.project();
        let main_lane = self.main_lane();
        let main_lane = main_lane.ok_or("This project has no main track.")?;
        let main = &project.tracks[main_lane];
        let mut props = manifest["component"]["defaults"]
            .as_object()
            .cloned()
            .unwrap_or_default();
        if let Some(scale) = usual_scale(&new.component, &project.canvas) {
            props.insert("size".to_owned(), number(scale));
        }
        props.extend(new.props.clone());
        let is_full = manifest["component"]["fullFrame"] == true;
        let size = natural_size(&new.component, Some(&props), &project.canvas);
        let area = size.filter(|_| !is_full).map(|size| {
            let margin = safe_margin(&project.canvas, project.theme.as_ref());
            let [x, y, w, h] = new.usual_box(size, &project.canvas, margin).map(round);
            match dropped_at {
                Some((over, down)) => [round(over - w / 2.0), round(down - h / 2.0), w, h],
                None => [x, y, w, h],
            }
        });
        let mut taken = taken_ids(project);
        let id = unique_id(new.component.trim_start_matches("component."), &mut taken);
        let fields = Fields::new()
            .text("id", &id)
            .text("type", "component")
            .text("component", &new.component)
            .number("duration", duration)
            .value("props", props.into());
        let fields = match &new.name {
            Some(name) if new.component == STICKER => fields.text("name", name),
            _ => fields,
        };
        let fields = match area {
            Some([x, y, w, h]) => fields.value(
                "transform",
                json!({ "x": number(x), "y": number(y), "w": number(w), "h": number(h) }),
            ),
            None => fields,
        };
        let mut ops = Vec::new();
        if is_full && start == main_end(project) && main.locked != Some(true) {
            ops.push(fields.insert_on(&main.id));
        } else {
            let track = self.overlay_for(start, duration, main_lane, &mut taken, &mut ops);
            ops.push(fields.number("start", start).insert_on(&track));
        }
        Ok(Added {
            plan: Plan::new(ops, new.summary(manifest)),
            item: id,
            start,
        })
    }

    /// Adds a graphic over the whole canvas at the playhead, over the footage and under the texts.
    pub fn add_graphic(&self, new: &NewGraphic, playhead: Frame) -> Planned<Added> {
        let main_lane = self.main_lane();
        let main_lane = main_lane.ok_or("This project has no main track.")?;
        let start = playhead.floor().max(0.0);
        let duration = round(GRAPHIC_SECONDS * self.fps());
        let mut taken = taken_ids(self.project());
        let id = unique_id(&new.id_base, &mut taken);
        let mut ops = Vec::new();
        let track = self.overlay_for(start, duration, main_lane, &mut taken, &mut ops);
        let item = Fields::new()
            .text("id", &id)
            .text("type", "graphic")
            .text("src", &new.src)
            .text("name", &new.name)
            .number("start", start)
            .number("duration", duration)
            .value("props", new.props.clone().into());
        ops.push(item.insert_on(&track));
        Ok(Added {
            plan: Plan::new(ops, format!("Add {}", new.name.to_lowercase())),
            item: id,
            start,
        })
    }

    /// The first track over the footage and under the texts with room, or a new one.
    fn overlay_for(
        &self,
        start: Frame,
        duration: Frame,
        main_lane: usize,
        taken: &mut HashSet<String>,
        ops: &mut Vec<Op>,
    ) -> Id {
        let above = &self.project().tracks[..main_lane];
        let texts = above
            .iter()
            .rposition(|track| track.kind == TrackKind::Text);
        let first = texts.map_or(0, |lane| lane + 1);
        let free = above[first..].iter().find(|track| {
            track.kind == TrackKind::Video
                && track.locked != Some(true)
                && is_free(track, start, duration)
        });
        free.map(|track| track.id.clone()).unwrap_or_else(|| {
            let new = NewTrack {
                id: unique_id("overlay", taken),
                kind: TrackKind::Video,
                name: self.next_overlay(),
            };
            ops.push(new.at(first));
            new.id
        })
    }

    fn next_overlay(&self) -> String {
        let tracks = self.project().tracks.iter();
        let overlays = tracks.filter(|track| {
            track.kind == TrackKind::Video && !track.is_main() && track.name.starts_with(OVERLAY)
        });
        match overlays.count() {
            0 => OVERLAY.to_owned(),
            count => format!("{OVERLAY} {}", count + 1),
        }
    }

    /// It comes without footage. The Inspector puts some on its screen.
    fn add_device_frame(
        &self,
        start: Frame,
        duration: Frame,
        dropped_at: Option<(f64, f64)>,
    ) -> Planned<Added> {
        let project = self.project();
        let main = self.main_lane();
        let main = main.ok_or("This project has no main track.")?;
        let mut taken = taken_ids(project);
        let id = unique_id("device", &mut taken);
        let area = usual_place(&project.canvas, dropped_at);
        let fields = Fields::new()
            .text("id", &id)
            .text("type", "component")
            .text("component", DEVICE_FRAME)
            .number("start", start)
            .number("duration", duration)
            .value("transform", area)
            .value("props", json!({ "device": "phone" }));
        let above = &project.tracks[..main];
        let texts = above
            .iter()
            .rposition(|track| track.kind == TrackKind::Text);
        let between = above[texts.map_or(0, |lane| lane + 1)..].iter().rev();
        let mut open = between.filter(|track| {
            track.kind == TrackKind::Video
                && track.locked != Some(true)
                && is_free(track, start, duration)
        });
        let mut ops = Vec::new();
        let track = open.next().map(|track| track.id.clone());
        let track = track.unwrap_or_else(|| {
            let names = project.tracks.iter().map(|track| track.name.as_str());
            let new = NewTrack {
                id: unique_id("overlay", &mut taken),
                kind: TrackKind::Video,
                name: free_name(names, "Device"),
            };
            ops.push(new.at(main));
            new.id
        });
        ops.push(fields.insert_on(&track));
        Ok(Added {
            plan: Plan::new(ops, "Add device frame"),
            item: id,
            start,
        })
    }
}
