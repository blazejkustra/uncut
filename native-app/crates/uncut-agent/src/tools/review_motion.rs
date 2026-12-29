//! What Uncut measures in the pictures of the film for its critic: a scan of small ones, runs of
//! full-size ones that follow each other, and the fast moves as the export blurs them.

use std::sync::Arc;
use std::time::Duration;

use uncut_compat::number::{round, to_fixed};
use uncut_core::Timeline;

use super::frames::{about_shake, about_sliver, captions, size_of};
use super::review_evidence::{Gathered, Wanted, named};
use super::sheets::grid_of;
use crate::critic::{
    Cast, Facts, Film, Measured, anchors, closer_frames, drop_of, flat_share, footage_share, runs,
    scan, scan_frames, strips, without_footage,
};
use crate::hosts::{Edit, FrameRenderer, FramesAsked, Sample, SamplesAsked, Sheet};

/// The shorter side of a sample, in pixels.
const SAMPLE: f64 = 200.0;
const TIME_TO_SCAN: Duration = Duration::from_secs(40);
const TIME_FOR_MORE: Duration = Duration::from_secs(10);
const MOST_BLURRED: usize = 3;
const MOST_SHAKES: usize = 3;

/// Footage that covers less of the frame than this has something around it, which is too much of one
/// colour from this share on.
const FULL: f64 = 0.65;
const FLAT: f64 = 0.35;

impl Wanted<'_> {
    pub(super) async fn motion(
        &self,
        host: &dyn FrameRenderer,
        timeline: &Timeline,
        cast: &Cast,
        gathered: &mut Gathered,
    ) -> Result<(), String> {
        let (part, fps) = (&self.part, self.fps());
        let storyboard = self.plan.storyboard.as_ref();
        let anchors = anchors(storyboard, part, fps);
        let canvas = self.canvas();
        let scale = (SAMPLE / canvas.width.min(canvas.height)).min(1.0);
        let size = size_of(canvas, canvas.width * scale);
        let width = size.0 as usize;
        let sample = |frames, within| {
            let asked = SamplesAsked {
                edit: Edit::of(&self.call.view),
                frames,
                size,
                within,
            };
            async move { host.sample(asked).await.map_err(|refusal| refusal.message) }
        };
        let mut samples = sample(scan_frames(&anchors, part, fps), TIME_TO_SCAN).await?;
        let closer = closer_frames(&samples, width, part, fps, self.intent, cast);
        if !closer.is_empty() {
            samples.extend(sample(closer, TIME_FOR_MORE).await?);
            samples.sort_by_key(|sample| sample.frame);
        }
        let film = Film {
            part,
            fps,
            width,
            intent: self.intent,
            cast,
            drop: drop_of(storyboard, part, fps),
        };
        let Facts { lines, found, fast } = scan(&samples, &film);
        gathered.motion = lines;
        gathered.measured.extend(found);
        let strips = strips(&anchors, part, fps);
        self.flat_ground(timeline, &strips, &samples, width, gathered);
        self.blurred(host, &fast, gathered).await?;
        let mut bare = Edit::of(&self.call.view);
        bare.project = Arc::new(without_footage(&bare.project));
        for run in runs(&anchors, &samples, part, fps, cast) {
            self.shaking(host, &bare, run.collect(), gathered).await?;
        }
        Ok(())
    }

    /// Footage in a small window on a ground of one colour.
    fn flat_ground(
        &self,
        timeline: &Timeline,
        strips: &[(String, Vec<i64>)],
        samples: &[Sample],
        width: usize,
        gathered: &mut Gathered,
    ) {
        let (mut flat, mut boxed) = (Vec::new(), Vec::new());
        for (_, frames) in strips {
            let (Some(first), Some(last)) = (frames.first(), frames.last()) else {
                continue;
            };
            let shown = samples.iter();
            let shown = shown.filter(|sample| (first..=last).contains(&&sample.frame));
            let share = median(shown.map(|sample| flat_share(sample, width)).collect());
            let Some(share) = share.filter(|share| *share > FLAT) else {
                continue;
            };
            flat.push(format!("{} % at f {last}", to_fixed(share * 100.0, 0)));
            if footage_share(timeline, *last).is_some_and(|share| share < FULL) {
                boxed.push((share, *last));
            }
        }
        if flat.is_empty() {
            return;
        }
        gathered.motion.push(format!(
            "How much of the picture is one flat colour: {}.",
            flat.join(", ")
        ));
        if boxed.len() * 2 <= strips.len() {
            return;
        }
        let (_, frame) = boxed[0];
        let share = median(boxed.iter().map(|(share, _)| *share).collect()).unwrap_or_default();
        gathered.measured.push(Measured {
            kind: "variety".to_string(),
            rule: "motion:flat".to_string(),
            what: format!(
                "The footage sits small on a flat ground: about {} % of the picture is one empty colour at {} of {} moments, first at f {frame}.",
                to_fixed(share * 100.0, 0),
                boxed.len(),
                strips.len()
            ),
            at: Some(self.seconds(frame)),
            is_finding: true,
            ..Measured::default()
        });
    }

    /// The beginning, the middle and the end of the fast moves, as the export draws them.
    async fn blurred(
        &self,
        host: &dyn FrameRenderer,
        moves: &[(i64, i64)],
        gathered: &mut Gathered,
    ) -> Result<(), String> {
        let canvas = self.canvas();
        let blur = self.call.view.project.motion_blur.as_ref();
        if blur.and_then(|blur| blur.on) == Some(false) {
            return Ok(());
        }
        for (from, to) in moves.iter().take(MOST_BLURRED) {
            let frames = [*from, (from + to) / 2, *to];
            let grid = grid_of(frames.len(), canvas.width / canvas.height, Some(3));
            let drawn = host.draw(FramesAsked {
                edit: Edit::of(&self.call.view),
                frames: frames.map(|frame| frame as f64).to_vec(),
                size: grid.cell,
                sheet: Some(Sheet {
                    captions: captions(&frames, canvas.fps),
                    grid,
                }),
                is_look: false,
                is_run: false,
                is_blurred: true,
            });
            let drawn = drawn.await.map_err(|refusal| refusal.message)?;
            let label = format!(
                "the fast move from f {from} to f {to} with the motion blur of the export (the other pictures have none): its words may not smear or double"
            );
            gathered.shown.extend(named(label, drawn));
        }
        Ok(())
    }

    /// What of the graphics moves by one pixel and back, and lines of one pixel along an edge.
    async fn shaking(
        &self,
        host: &dyn FrameRenderer,
        graphics: &Edit,
        frames: Vec<i64>,
        gathered: &mut Gathered,
    ) -> Result<(), String> {
        let canvas = self.canvas();
        let drawn = host.draw(FramesAsked {
            edit: graphics.clone(),
            frames: frames.iter().map(|frame| *frame as f64).collect(),
            size: (canvas.width as u32, canvas.height as u32),
            sheet: None,
            is_look: false,
            is_run: true,
            is_blurred: false,
        });
        let drawn = drawn.await.map_err(|refusal| refusal.message)?;
        let shakes = drawn.shakes.first().map(|shake| {
            let rule = "motion:shake".to_string();
            (
                rule,
                about_shake(shake, canvas.fps),
                shake.frame,
                shake.back,
            )
        });
        let slivers = drawn.slivers.iter().map(|sliver| {
            let rule = format!("motion:sliver:{}", sliver.edge);
            (
                rule,
                about_sliver(sliver, canvas.fps),
                sliver.start,
                sliver.end,
            )
        });
        for (rule, what, from, to) in shakes.into_iter().chain(slivers) {
            let known = gathered.measured.iter();
            let known = known.filter(|it| it.rule == rule).count();
            let most = if rule == "motion:shake" {
                MOST_SHAKES
            } else {
                1
            };
            if known < most {
                gathered.measured.push(Measured {
                    kind: "motion".to_string(),
                    rule,
                    what,
                    at: Some(self.seconds(from)),
                    to: Some(self.seconds(to)),
                    is_hard: false,
                    is_finding: true,
                });
            }
        }
        Ok(())
    }

    fn seconds(&self, frame: i64) -> f64 {
        round(frame as f64 / self.fps() * 100.0) / 100.0
    }
}

fn median(mut values: Vec<f64>) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    values.get(values.len() / 2).copied()
}
