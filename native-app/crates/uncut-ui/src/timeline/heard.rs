//! What the lanes show of the sound itself: the beats of the music, and how far a sound goes down
//! under speech.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui::{AppContext as _, Context, Pixels, Point, Task};
use uncut_core::captions::shown_languages;
use uncut_core::plan::{BeatMap, Beats, LEAST_BEAT_PIXELS};
use uncut_core::sound::duck_media;
use uncut_core::{DuckCurve, Envelope, Timeline, duck_curves};
use uncut_model::{Id, Project};

use super::board::{Board, Clip};
use super::lanes::Lanes;
use super::paint::{Blocks, block_at, blocks, captions_of};
use crate::analyses::Analyses;
use crate::menus::{Ask, ask_panel};

const DUCK: &str = "audio.duck";

pub type Curves = HashMap<Id, DuckCurve>;

#[derive(Default)]
pub struct Heard {
    pub beats: Arc<BeatMap>,
    pub curves: Arc<Curves>,
    pub blocks: Arc<Blocks>,
    grouping: Option<Task<()>>,
    /// The project and the results the curves were made of.
    made_of: Option<(Arc<Project>, u64)>,
    making: Option<Task<()>>,
}

/// The media of everything that can be heard.
fn sounding(board: &Board) -> Vec<Id> {
    let mut seen = HashSet::new();
    let media = board.clips().filter_map(|(_, clip)| {
        let media = clip.media.as_ref()?;
        let probe = media.probe.as_ref();
        let is_silent = probe.is_some_and(|probe| probe.has_audio == Some(false));
        (!is_silent && media.kind != uncut_model::MediaKind::Image).then_some(&media.id)
    });
    media.filter(|id| seen.insert(*id)).cloned().collect()
}

fn ducks(project: &Project) -> bool {
    project.tracks.iter().any(|track| {
        let mixer = track.mixer.as_ref();
        let mut effects = mixer
            .and_then(|mixer| mixer.effects.as_ref())
            .into_iter()
            .flatten();
        effects.any(|effect| effect.module == DUCK)
    })
}

/// Beats as snapping needs them.
pub fn beats_at(beats: &BeatMap, per_frame: f64) -> Beats<'_> {
    Beats {
        by_media: beats,
        pixels_per_frame: per_frame,
    }
}

/// The frames of a clip on which its beats fall, none when they would crowd.
pub fn beats_of(board: &Board, clip: &Clip, beats: &BeatMap, per_frame: f64) -> Vec<f64> {
    let is_known = clip
        .media
        .as_ref()
        .is_some_and(|it| beats.contains_key(&it.id));
    if !is_known {
        return Vec::new();
    }
    let beats = beats_at(beats, per_frame);
    board
        .desk()
        .visible_beats(&clip.item, &beats, LEAST_BEAT_PIXELS)
}

impl Lanes {
    /// Reads what the project's sounds need, and draws again when something came.
    pub(super) fn hear(&mut self, cx: &mut Context<Self>) {
        let session = self.models.session.read(cx);
        let Some(board) = session.kept_board() else {
            self.heard = Heard::default();
            return;
        };
        let analyses = self.models.analyses.clone();
        let is_new = self
            .heard
            .made_of
            .as_ref()
            .is_none_or(|(project, _)| !Arc::ptr_eq(project, &board.project));
        if is_new {
            let media = sounding(&board);
            analyses.update(cx, |analyses, cx| analyses.need_beats(&media, cx));
            self.group_captions(&board, cx);
        }
        let beats = analyses.read(cx).beats().clone();
        if !Arc::ptr_eq(&beats, &self.heard.beats) {
            self.heard.beats = beats;
            cx.notify();
        }
        let version = analyses.read(cx).version;
        let is_known = self
            .heard
            .made_of
            .as_ref()
            .is_some_and(|(_, known)| *known == version && !is_new);
        if is_known {
            return;
        }
        self.heard.made_of = Some((board.project.clone(), version));
        self.draw_ducking(&board.project, cx);
    }

    fn group_captions(&mut self, board: &Board, cx: &mut Context<Self>) {
        let captions = captions_of(board);
        if captions.is_empty() {
            self.heard.blocks = Arc::default();
            self.heard.grouping = None;
            return;
        }
        let project = board.project.clone();
        let blocks = cx.background_spawn(async move { blocks(&project, &captions) });
        self.heard.grouping = Some(cx.spawn(async move |this, cx| {
            let blocks = blocks.await;
            this.update(cx, |this, cx| {
                this.heard.grouping = None;
                if *this.heard.blocks != blocks {
                    this.heard.blocks = Arc::new(blocks);
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    /// Brings the playhead to the card that was pressed, whose words or translation the
    /// Inspector then has.
    pub(super) fn go_to_card(
        &mut self,
        board: &Board,
        id: &str,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some((blocks, clip)) = self.heard.blocks.get(id).zip(board.clip(id)) else {
            return;
        };
        let local = self.scale(cx).frame(self.local(at, cx).0) - clip.start;
        let Some(block) = block_at(blocks, local) else {
            return;
        };
        let frame = clip.start + block.from;
        self.models
            .transport
            .update(cx, |transport, cx| transport.seek(frame, cx));
        if shown_languages(&clip.item)[0].is_some() {
            ask_panel(Ask::WriteTranslation, &self.models, cx);
        }
    }

    fn draw_ducking(&mut self, project: &Arc<Project>, cx: &mut Context<Self>) {
        if !ducks(project) {
            self.heard.making = None;
            if !self.heard.curves.is_empty() {
                self.heard.curves = Arc::default();
                cx.notify();
            }
            return;
        }
        let analyses = self.models.analyses.clone();
        let project = project.clone();
        let timeline = cx.background_spawn(async move {
            let timeline = Timeline::new(&project);
            let media = duck_media(&timeline);
            (timeline, media)
        });
        self.heard.making = Some(cx.spawn(async move |this, cx| {
            let (timeline, media) = timeline.await;
            let levels = cx.update(|cx| {
                analyses.update(cx, |analyses, cx| {
                    analyses.need_levels(&media, cx);
                    levels_of(analyses, &media)
                })
            });
            let curves = cx.background_spawn(async move {
                duck_curves(&timeline, &|media| levels.get(media).cloned())
            });
            let curves = curves.await;
            this.update(cx, |this, cx| {
                this.heard.making = None;
                if *this.heard.curves != curves {
                    this.heard.curves = Arc::new(curves);
                    cx.notify();
                }
            })
            .ok();
        }));
    }
}

fn levels_of(analyses: &Analyses, media: &[Id]) -> HashMap<Id, Arc<Envelope>> {
    let levels = media
        .iter()
        .filter_map(|id| Some((id.clone(), analyses.level(id)?)));
    levels.collect()
}
