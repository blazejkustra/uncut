use std::collections::HashSet;

use serde_json::Value;
use uncut_compat::json;
use uncut_compat::number::{round, to_fixed};
use uncut_model::timeline::main_end;
use uncut_model::{Frame, Id, Item, ItemType, JsonField, Object, TrackKind, Transform};

use super::read::TimedText;
use super::write::Cue;
use super::{TRACK_NAME, is_subtitle_track};
use crate::arrange::{taken_ids, unique_id};
use crate::captions::{DEFAULT_LOOK, caption_box, without_marks};
use crate::plan::fields::{Fields, NewTrack};
use crate::plan::{Desk, Plan, Planned};

/// An edit that puts the cues of a file on the timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportedCues {
    pub plan: Plan,
    pub track: Id,
    pub cues: usize,
    /// Left out, because they start after the end of the edit.
    pub clipped: usize,
    /// Joined with another one that starts on the same frame.
    pub joined: usize,
}

/// The cues as they go on a track: none overlap.
#[derive(Default)]
struct Placed {
    cues: Vec<Cue>,
    clipped: usize,
    joined: usize,
}

/// Where a cue sits, so that its last line is where the last line of captions is.
struct Place {
    style: Object,
    transform: Object,
    bottom: f64,
    line: f64,
    padding: f64,
}

impl Desk {
    /// Puts subtitles read from a file on a new track over everything, one text for each cue.
    /// `taken`: ids that earlier parts of the same edit use. Those made here are added.
    pub fn import_subtitles(
        &self,
        cues: &[TimedText],
        name: &str,
        taken: &mut HashSet<Id>,
    ) -> Planned<ImportedCues> {
        let project = self.project();
        let length = main_end(project);
        let placed = Placed::new(cues, project.canvas.fps, length);
        if placed.cues.is_empty() {
            let seconds = to_fixed(length / project.canvas.fps, 1);
            return Err(format!(
                "Every cue in {name} starts after the end of the edit ({seconds} s)."
            ));
        }
        taken.extend(taken_ids(project));
        let tracks = project.tracks.iter();
        let track_name = match tracks.filter(|track| is_subtitle_track(track)).count() {
            0 => TRACK_NAME.to_owned(),
            count => format!("{TRACK_NAME} {}", count + 1),
        };
        let track = NewTrack {
            id: unique_id("subtitles-track", taken),
            kind: TrackKind::Text,
            name: track_name,
        };
        let place = self.subtitle_place();
        let texts = placed.cues.iter().map(|cue| {
            let id = unique_id("sub", taken);
            place.text(&id, cue).insert_on(&track.id)
        });
        let ops = std::iter::once(track.at(0)).chain(texts).collect();
        Ok(ImportedCues {
            plan: Plan::new(ops, format!("Import subtitles {name}")),
            track: track.id,
            cues: placed.cues.len(),
            clipped: placed.clipped,
            joined: placed.joined,
        })
    }

    fn subtitle_place(&self) -> Place {
        let look = self.caption_look(DEFAULT_LOOK, 1.0);
        let look = look.expect("the captions' look comes with the app");
        let project = self.project();
        let mut captions = Item::new("captions".to_owned(), ItemType::Captions, 1.0);
        captions.style = Some(look.style.clone());
        captions.transform = Transform::from_value(Value::Object(look.transform.clone())).ok();
        let two = caption_box(&captions, &project.canvas, project.theme.as_ref());
        let one_line = Fields::new().number("maxLines", 1.0).into_value();
        captions.lines = JsonField::from_value(one_line).ok();
        let one = caption_box(&captions, &project.canvas, project.theme.as_ref());
        let line = two.height - one.height;
        Place {
            style: look.style,
            transform: look.transform,
            bottom: two.bottom(),
            line,
            padding: one.height - line,
        }
    }
}

impl Placed {
    fn new(cues: &[TimedText], fps: f64, length: Frame) -> Self {
        let end = if length > 0.0 { length } else { f64::INFINITY };
        let mut placed = Self::default();
        let mut sorted: Vec<_> = cues.iter().collect();
        sorted.sort_by(|a, b| a.start.total_cmp(&b.start));
        for cue in sorted {
            let from = round(cue.start * fps);
            if from >= end {
                placed.clipped += 1;
                continue;
            }
            let to = round(cue.end * fps).max(from + 1.0).min(end);
            placed.add(from, to, without_marks(&cue.text));
        }
        placed
    }

    fn add(&mut self, from: Frame, to: Frame, text: String) {
        match self.cues.last_mut() {
            Some(last) if last.from == from => {
                last.text = format!("{}\n{text}", last.text);
                last.to = last.to.max(to);
                self.joined += 1;
                return;
            }
            Some(last) => last.to = last.to.min(from),
            None => {}
        }
        self.cues.push(Cue { from, to, text });
    }
}

impl Place {
    fn text(&self, id: &str, cue: &Cue) -> Fields {
        let lines = cue.text.split('\n').count() as f64;
        let top = round(self.bottom - lines * self.line - self.padding);
        let mut transform = self.transform.clone();
        json::insert(&mut transform, "y", json::number(top));
        Fields::new()
            .text("id", id)
            .text("type", "text")
            .number("start", cue.from)
            .number("duration", cue.to - cue.from)
            .text("text", &cue.text)
            .value("style", Value::Object(self.style.clone()))
            .value("transform", Value::Object(transform))
    }
}
