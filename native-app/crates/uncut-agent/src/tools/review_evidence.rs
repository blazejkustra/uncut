//! What the critic looks at: pictures of the film as it is now, and what Uncut measured in it.

use std::ops::Range;
use std::time::Duration;

use serde_json::Value;
use uncut_compat::json::stringify;
use uncut_compat::number::round;
use uncut_model::{Canvas, Frame};

use super::Call;
use super::frames::{NOT_HERE, captions, size_of};
use super::legible;
use super::sheets::{frames_of, grid_of};
use crate::critic::{
    Claim, Facts, Intent, Measured, Sample, Shown, anchors, scan, scan_frames, strips,
};
use crate::hosts::{Edit, FrameRenderer, FramesAsked, FramesDrawn, Measuring, SamplesAsked, Sheet};
use crate::plan::Rubric;
use uncut_protocol::agent::{AgentPlan, StoryboardBeat};

const SHEET: i64 = 16;
const PHONE: f64 = 360.0;
const MOST_PHONE: usize = 8;
const FIXED: f64 = 720.0;
const MOST_FIXED: usize = 6;
const SAMPLE: f64 = 160.0;
const TIME_TO_SCAN: Duration = Duration::from_secs(40);

#[derive(Default)]
pub(super) struct Gathered {
    pub shown: Vec<Shown>,
    pub measured: Vec<Measured>,
    pub sound: Vec<String>,
    pub motion: Vec<String>,
    pub sizes: Option<String>,
}

pub(super) struct Wanted<'a> {
    pub call: &'a Call,
    pub part: Range<i64>,
    pub plan: &'a AgentPlan,
    pub rubric: &'a Rubric,
    pub claims: &'a [Claim],
    pub intent: Intent,
}

impl Wanted<'_> {
    fn canvas(&self) -> &Canvas {
        &self.call.view.project.canvas
    }

    fn fps(&self) -> f64 {
        self.canvas().fps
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
        gathered.sizes = legible::note(&phone, &drawn.read, self.canvas().height);
        for (frame, picture) in phone.iter().zip(drawn.pictures) {
            let label = format!("f {frame} ({} s) as wide as on a phone", at(*frame, fps));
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
        let fps = self.fps();
        let anchors = anchors(self.plan.storyboard.as_ref(), &self.part, fps);
        let canvas = self.canvas();
        let size = size_of(canvas, SAMPLE.min(canvas.width));
        let samples = frames.sample(SamplesAsked {
            edit,
            frames: scan_frames(&anchors, &self.part, fps),
            size,
            within: TIME_TO_SCAN,
        });
        let samples = samples.await.map_err(|refusal| refusal.message)?;
        let samples = samples.into_iter();
        let samples: Vec<_> = samples
            .map(|(frame, grey)| Sample { frame, grey })
            .collect();
        let Facts { lines, found } = scan(&samples, size.0 as usize, &self.part, fps, self.intent);
        gathered.motion = lines;
        gathered.measured.extend(found);
        Ok(())
    }

    /// None for what lies outside the part and for matters of taste.
    fn measured_of(&self, finding: &Value) -> Option<Measured> {
        let rule = finding["id"].as_str()?;
        let key = finding["key"].as_str().unwrap_or_default();
        let family = key.split(':').take(2).collect::<Vec<_>>().join(":");
        let (kind, is_hard, is_finding) = match (rule, family.as_str()) {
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

fn named(label: String, drawn: FramesDrawn) -> impl Iterator<Item = Shown> {
    drawn.pictures.into_iter().map(move |picture| Shown {
        label: label.clone(),
        picture,
    })
}
