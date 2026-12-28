//! What the critic looks at: pictures of the film as it is now, and what Uncut measured in it.

use std::ops::Range;
use std::path::PathBuf;

use serde_json::Value;
use uncut_compat::json::stringify;
use uncut_compat::number::round;
use uncut_core::Timeline;
use uncut_model::{Canvas, Frame};

use super::Call;
use super::frames::{NOT_HERE, captions, size_of};
use super::legible::Floor;
use super::sheets::{frames_of, grid_of};
use crate::critic::{
    Cast, Claim, Intent, Measured, Shown, about_typing, anchors, promised_words, strips,
};
use crate::hosts::{Broken, Edit, FrameRenderer, FramesAsked, FramesDrawn, Measuring, Sheet};
use crate::js::cut;
use crate::plan::Rubric;
use uncut_protocol::agent::{AgentPlan, StoryboardBeat};

const SHEET: i64 = 16;
const PHONE: f64 = 360.0;
const MOST_PHONE: usize = 8;
const FIXED: f64 = 720.0;
const MOST_FIXED: usize = 6;
const LONGEST_NAME: usize = 60;
const LARGEST_SCRIPT: u64 = 1024 * 1024;

#[derive(Default)]
pub(super) struct Gathered {
    pub shown: Vec<Shown>,
    pub measured: Vec<Measured>,
    pub sound: Vec<String>,
    pub motion: Vec<String>,
    pub sizes: Vec<String>,
    /// About the prompt that the film shows being typed.
    pub typed: Option<String>,
}

pub(super) struct Wanted<'a> {
    pub call: &'a Call,
    pub part: Range<i64>,
    pub plan: &'a AgentPlan,
    pub rubric: &'a Rubric,
    pub claims: &'a [Claim],
    pub intent: Intent,
    pub request: &'a str,
    /// What the user wrote in the chat, the newest last.
    pub messages: &'a [String],
}

impl Wanted<'_> {
    pub fn canvas(&self) -> &Canvas {
        &self.call.view.project.canvas
    }

    pub fn fps(&self) -> f64 {
        self.canvas().fps
    }

    /// Where the export would stop at a graphic.
    pub async fn broken(&self) -> Result<Option<Broken>, String> {
        let host = self.call.caller.hosts().frames.clone().ok_or(NOT_HERE)?;
        let edit = Edit::of(&self.call.view);
        let broken = host.rehearse(edit, Some(self.part.clone())).await;
        broken.map_err(|refusal| refusal.message)
    }

    pub async fn pictures(&self, gathered: &mut Gathered) -> Result<(), String> {
        let host = self.call.caller.hosts().frames.clone().ok_or(NOT_HERE)?;
        let host = &*host;
        let fps = self.fps();
        let frames = frames_of(self.part.start, self.part.end, None, SHEET)?;
        let label = "contact sheet of the whole video, left to right, top to bottom";
        let drawn = self.sheet(host, &frames, None).await?;
        gathered.shown.extend(named(label.to_string(), drawn));

        let phone = self.phone_frames();
        let drawn = self.loose(host, &phone, PHONE).await?;
        let floor = Floor::of(self.request, self.canvas().height);
        let sizes = [floor.note(&phone, &drawn.read), floor.wish()];
        gathered.sizes = sizes.into_iter().flatten().collect();
        for (frame, picture) in phone.iter().zip(drawn.pictures) {
            let label = format!(
                "f {frame} ({} s) as wide as on a phone{}",
                at(*frame, fps),
                self.shot_at(*frame)
            );
            gathered.shown.push(Shown { label, picture });
        }

        let fixed = self.claims.iter().filter_map(|claim| {
            let frame = round(claim.at? * fps) as i64;
            Some((claim, frame.clamp(self.part.start, self.part.end - 1)))
        });
        let fixed: Vec<_> = fixed.take(MOST_FIXED).collect();
        if !fixed.is_empty() {
            let frames: Vec<_> = fixed.iter().map(|(_, frame)| *frame).collect();
            let drawn = self.loose(host, &frames, FIXED).await?;
            for ((claim, frame), picture) in fixed.iter().zip(drawn.pictures) {
                let label = format!("f {frame}: the moment of the claimed fix {}", claim.defect);
                gathered.shown.push(Shown { label, picture });
            }
        }

        let anchors = anchors(self.plan.storyboard.as_ref(), &self.part, fps);
        for (name, frames) in strips(&anchors, &self.part, fps) {
            let drawn = self.sheet(host, &frames, Some(frames.len() as i64)).await?;
            let label = format!("frame strip around the start of {name}, left to right");
            gathered.shown.extend(named(label, drawn));
        }
        Ok(())
    }

    /// The beginning, 2 seconds in, how each shot ends, and the last frame.
    fn phone_frames(&self) -> Vec<i64> {
        let last = self.part.end - 1;
        let fps = self.fps();
        let beats = self.plan.storyboard.iter().flat_map(|it| &it.beats);
        let end = |beat: &StoryboardBeat| self.part.start + round(beat.end * fps) as i64 - 1;
        let ends: Vec<_> = beats
            .map(end)
            .filter(|end| self.part.contains(end))
            .collect();
        let ends = match ends.is_empty() {
            true => frames_of(self.part.start, self.part.end, None, 5).unwrap_or_default(),
            false => ends,
        };
        let room = MOST_PHONE - 3;
        let ends = ends.iter().enumerate();
        let count = ends.len();
        let ends = ends.filter(|(place, _)| {
            count <= room || place * room / count != (place + 1) * room / count
        });
        let start = [self.part.start, self.part.start + round(2.0 * fps) as i64];
        let frames = start
            .into_iter()
            .chain(ends.map(|(_, end)| *end))
            .chain([last]);
        let mut frames: Vec<_> = frames.filter(|frame| self.part.contains(frame)).collect();
        frames.sort_unstable();
        frames.dedup();
        frames
    }

    /// The shot that a frame is in, with the words that the storyboard promises there.
    fn shot_at(&self, frame: i64) -> String {
        let beats = self.plan.storyboard.iter().flat_map(|it| &it.beats);
        let at = (frame - self.part.start) as f64 / self.fps();
        let mut beats = beats.enumerate();
        let Some((number, beat)) = beats.find(|(_, beat)| (beat.start..beat.end).contains(&at))
        else {
            return String::new();
        };
        let name = format!(
            ", in shot {} {}",
            number + 1,
            cut(&beat.title, LONGEST_NAME)
        );
        let words = promised_words(beat);
        let words: Vec<_> = words.iter().map(|words| format!("\"{words}\"")).collect();
        match words.is_empty() {
            true => name,
            false => format!("{name}, whose words are {}", words.join(", ")),
        }
    }

    async fn loose(
        &self,
        host: &dyn FrameRenderer,
        frames: &[i64],
        width: f64,
    ) -> Result<FramesDrawn, String> {
        let canvas = self.canvas();
        self.drawn(host, frames, size_of(canvas, canvas.width.min(width)), None)
            .await
    }

    async fn sheet(
        &self,
        host: &dyn FrameRenderer,
        frames: &[i64],
        columns: Option<i64>,
    ) -> Result<FramesDrawn, String> {
        let canvas = self.canvas();
        let grid = grid_of(frames.len(), canvas.width / canvas.height, columns);
        let sheet = Sheet {
            captions: captions(frames, canvas.fps),
            grid: grid.clone(),
        };
        self.drawn(host, frames, grid.cell, Some(sheet)).await
    }

    async fn drawn(
        &self,
        host: &dyn FrameRenderer,
        frames: &[i64],
        size: (u32, u32),
        sheet: Option<Sheet>,
    ) -> Result<FramesDrawn, String> {
        let drawn = host.draw(FramesAsked {
            edit: Edit::of(&self.call.view),
            frames: frames.iter().map(|frame| *frame as Frame).collect(),
            size,
            is_look: sheet.is_none(),
            sheet,
            is_run: false,
            is_blurred: false,
        });
        drawn.await.map_err(|refusal| refusal.message)
    }

    pub async fn measured(&self, gathered: &mut Gathered) -> Result<(), String> {
        let hosts = self.call.caller.hosts();
        let edit = Edit::of(&self.call.view);
        if let Some(workshop) = &hosts.workshop {
            let evidence = workshop.evidence(edit.clone(), self.rubric.sound).await;
            let evidence = evidence.map_err(|refusal| refusal.message)?;
            let findings = evidence.findings.iter();
            let findings = findings.filter_map(|finding| self.measured_of(finding));
            gathered.measured.extend(findings);
            gathered.sound = evidence.sound;
        }
        let Some(frames) = &hosts.frames else {
            return Ok(());
        };
        let mix = frames.measure(edit.clone(), Measuring::Sound).await;
        match mix {
            Ok(Some(mix)) => gathered
                .sound
                .push(format!("Measured: {}", stringify(&mix))),
            Ok(None) => gathered.sound.push("The mix is silent.".to_string()),
            Err(refusal) => tracing::warn!("the critic has no loudness: {}", refusal.message),
        }
        let timeline = Timeline::new(&self.call.view.project);
        let cast = Cast::of(&timeline);
        let scripts = self.scripts(&cast).await;
        let typed = about_typing(self.messages, &scripts);
        gathered.typed = typed.fact;
        gathered.measured.extend(typed.found);
        self.motion(&**frames, &timeline, &cast, gathered).await
    }

    async fn scripts(&self, cast: &Cast) -> Vec<String> {
        let folder = &self.call.view.folder;
        let files: Vec<_> = cast.scripts.iter().map(|src| folder.join(src)).collect();
        let read = tokio::task::spawn_blocking(move || {
            let is_small = |file: &PathBuf| {
                let known = std::fs::metadata(file);
                known.is_ok_and(|known| known.len() <= LARGEST_SCRIPT)
            };
            let files = files.into_iter().filter(is_small);
            files
                .filter_map(|file| std::fs::read_to_string(file).ok())
                .collect()
        });
        read.await.unwrap_or_default()
    }

    /// None for what lies outside the part and for matters of taste.
    fn measured_of(&self, finding: &Value) -> Option<Measured> {
        let rule = finding["id"].as_str()?;
        let key = finding["key"].as_str().unwrap_or_default();
        let family = key.split(':').take(2).collect::<Vec<_>>().join(":");
        let (kind, is_hard, is_finding) = match (rule, family.as_str()) {
            (_, "font-missing:system") => ("font", false, true),
            ("font-missing", _) => ("font", true, true),
            ("layout-off-centre", _) => ("off-centre", true, true),
            ("layout-round-text-box", _) => ("overflow", true, true),
            ("sound", "sound:density" | "sound:loud") => {
                ("sound", self.rubric.hard.contains(&"sound"), true)
            }
            ("sound", _) => ("sound", false, false),
            (rule, _) if rule.starts_with("layout-") => ("overflow", false, false),
            _ => return None,
        };
        let seconds = |frame: f64| round(frame / self.fps() * 100.0) / 100.0;
        let frame = finding["frame"].as_f64();
        let end = finding["range"]["end"].as_f64();
        let is_there = frame.is_none_or(|frame| {
            let last = end.unwrap_or(frame);
            last >= self.part.start as f64 && frame < self.part.end as f64
        });
        is_there.then(|| Measured {
            kind: kind.to_string(),
            rule: if rule == "sound" {
                family
            } else {
                rule.to_string()
            },
            what: finding["message"].as_str().unwrap_or_default().to_string(),
            at: frame.map(seconds),
            to: end.map(seconds),
            is_hard,
            is_finding,
        })
    }
}

fn at(frame: i64, fps: f64) -> String {
    uncut_compat::number::to_fixed(frame as f64 / fps, 2)
}

pub(super) fn named(label: String, drawn: FramesDrawn) -> impl Iterator<Item = Shown> {
    drawn.pictures.into_iter().map(move |picture| Shown {
        label: label.clone(),
        picture,
    })
}
