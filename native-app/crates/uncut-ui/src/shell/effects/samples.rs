//! The pictures of the tiles: the user's own clip with each effect on it, and the two clips of a
//! cut with each transition between them, drawn by the renderer that draws the film.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use gpui::{AppContext as _, Context, RenderImage, Task};
use serde_json::{Value, json};
use uncut_core::Timeline;
use uncut_core::plan::transition_info;
use uncut_model::{Id, Item, JsonField as _, MediaKind, Project, ProjectLut};

use crate::host::{Artwork, Grab};
use crate::pictures::picture;
use crate::timeline::applied::{Applied, has_picture};
use crate::timeline::board::{Board, Clip};

/// How many frames a tile plays under the pointer.
pub const STEPS: usize = 12;
/// The seconds of the clip that they go through.
const PLAYS: f64 = 1.2;
/// In the pixels of a screen with two to a point.
const WIDTH: f64 = 272.0;
const LEAST_HEIGHT: f64 = 153.0;
/// The selection changes many times while it is walked through.
const SETTLE: Duration = Duration::from_millis(350);

/// A clip, at the frame of its media the samples start from.
#[derive(Clone, Debug, PartialEq)]
pub struct Shot {
    media: Id,
    from: f64,
}

/// What the samples are made of.
#[derive(Clone, Default)]
pub struct Base {
    project: Option<Arc<Project>>,
    pub clip: Option<Shot>,
    pub cut: Option<(Shot, Shot)>,
    luts: Vec<Id>,
}

impl Base {
    pub fn new(board: &Board, clip: Option<&Clip>, cut: Option<(&Clip, &Clip)>) -> Self {
        let middle = |clip: &Clip| shot(clip, clip.duration / 2.0);
        let clip = clip.and_then(middle);
        let cut = cut
            .and_then(|(before, after)| Some((shot(before, before.duration)?, shot(after, 0.0)?)));
        Self {
            project: Some(board.project.clone()),
            cut: cut.or_else(|| Some((clip.clone()?, clip.clone()?))),
            clip,
            luts: luts_of(&board.project).map(|lut| lut.id.clone()).collect(),
        }
    }

    fn is_like(&self, other: &Self) -> bool {
        self.clip == other.clip && self.cut == other.cut && self.luts == other.luts
    }
}

pub fn luts_of(project: &Project) -> impl Iterator<Item = &Arc<ProjectLut>> {
    project.luts.iter().flatten()
}

fn shot(clip: &Clip, local: f64) -> Option<Shot> {
    let media = clip.media.as_ref().filter(|_| has_picture(clip))?;
    let from = match media.kind {
        MediaKind::Video => clip.item.in_frame.unwrap_or(0.0) + local * clip.speed(),
        _ => 0.0,
    };
    Some(Shot {
        media: media.id.clone(),
        from: from.round(),
    })
}

type Key = (usize, usize);

pub struct Samples {
    artwork: Arc<dyn Artwork>,
    base: Base,
    kept: HashMap<Key, Arc<RenderImage>>,
    asked: HashSet<Key>,
    waiting: VecDeque<(Key, Applied)>,
    drawing: Option<Task<()>>,
    settling: Option<Task<()>>,
}

impl Samples {
    pub fn new(artwork: Arc<dyn Artwork>) -> Self {
        Self {
            artwork,
            base: Base::default(),
            kept: HashMap::new(),
            asked: HashSet::new(),
            waiting: VecDeque::new(),
            drawing: None,
            settling: None,
        }
    }

    #[cfg(feature = "driver")]
    pub fn is_waiting(&self) -> bool {
        self.drawing.is_some() || self.settling.is_some()
    }

    /// Draws them from other clips. The old pictures stay until then.
    pub fn follow(&mut self, base: Base, cx: &mut Context<Self>) {
        if self.base.is_like(&base) {
            return;
        }
        let is_first = self.base.clip.is_none() && self.base.cut.is_none();
        self.base = base;
        self.waiting.clear();
        self.drawing = None;
        let wait = if is_first { Duration::ZERO } else { SETTLE };
        self.settling = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update(cx, |this, cx| {
                this.settling = None;
                this.asked.clear();
                this.kept.retain(|(_, step), _| *step == 0);
                cx.notify();
            })
            .ok();
        }));
    }

    /// The picture of a tile, the one at rest while a step isn't drawn yet.
    pub fn of(
        &mut self,
        tile: usize,
        step: usize,
        applied: &Applied,
        cx: &mut Context<Self>,
    ) -> Option<Arc<RenderImage>> {
        let key = (tile, step);
        let can_draw = self.settling.is_none() && self.base.clip.is_some();
        if can_draw && self.asked.insert(key) {
            match step {
                0 => self.waiting.push_back((key, applied.clone())),
                _ => self.waiting.push_front((key, applied.clone())),
            }
            self.draw_next(None, cx);
        }
        let kept = self.kept.get(&key).or_else(|| self.kept.get(&(tile, 0)));
        kept.cloned()
    }

    /// Other tiles stand there now, from this one on.
    pub fn forget_from(&mut self, tile: usize, cx: &mut Context<Self>) {
        self.kept.retain(|(at, _), _| *at < tile);
        self.asked.retain(|(at, _)| *at < tile);
        self.waiting.retain(|((at, _), _)| *at < tile);
        self.drawing = None;
        self.draw_next(None, cx);
    }

    fn draw_next(&mut self, open: Option<Box<dyn Grab>>, cx: &mut Context<Self>) {
        if self.drawing.is_some() {
            return;
        }
        let Some((key, applied)) = self.waiting.pop_front() else {
            return;
        };
        let (artwork, base) = (self.artwork.clone(), self.base.clone());
        let drawn = cx.background_spawn(async move {
            let mut grab = open.or_else(|| artwork.grab())?;
            let drawn = draw(&base, &applied, key.1, &mut *grab);
            Some((grab, drawn))
        });
        self.drawing = Some(cx.spawn(async move |this, cx| {
            let drawn = drawn.await;
            this.update(cx, |this, cx| {
                this.drawing = None;
                match drawn {
                    Some((grab, image)) => {
                        if let Some(image) = image
                            && let Some(old) = this.kept.insert(key, image)
                        {
                            cx.drop_image(old, None);
                        }
                        this.draw_next(Some(grab), cx);
                    }
                    None => this.waiting.clear(),
                }
                cx.notify();
            })
            .ok();
        }));
    }
}

/// Blocks.
fn draw(
    base: &Base,
    applied: &Applied,
    step: usize,
    grab: &mut dyn Grab,
) -> Option<Arc<RenderImage>> {
    let project = base.project.as_ref()?;
    let fps = project.canvas.fps;
    let (made, from, length) = match applied {
        Applied::Transition(module) => with_transition(base, module, fps)?,
        _ => with_effect(base, applied, fps)?,
    };
    let part = match step {
        0 => 0.35,
        step => step as f64 / (STEPS - 1) as f64,
    };
    let frame = (from + part * (length - 1.0)).round();
    let shape = project.canvas.height / project.canvas.width;
    let height = (WIDTH * shape).max(LEAST_HEIGHT).round() as u32;
    let drawn = grab.grab(&Arc::new(Timeline::new(&made)), frame, height)?;
    picture(drawn)
}

/// The project with nothing but these items on its main track.
fn sample(project: &Project, items: Vec<Value>) -> Option<Arc<Project>> {
    let uses = |media: &Id| items.iter().any(|item| item["media"] == media.as_str());
    let media = project.media.iter().filter(|media| uses(&media.id));
    let media: Vec<Value> = media.map(|media| media.to_value()).collect();
    let made = json!({
        "format": "uncut/0",
        "name": "Sample",
        "canvas": project.canvas.to_value(),
        "media": media,
        "tracks": [
            { "id": "main", "kind": "video", "role": "main", "name": "Main", "items": items },
        ],
    });
    Project::from_value(made).ok().map(Arc::new)
}

fn clip_of(id: &str, shot: &Shot, from: f64, length: f64) -> Value {
    json!({
        "id": id, "type": "clip", "media": shot.media,
        "in": from.max(0.0), "duration": length, "mute": true,
    })
}

fn with_effect(base: &Base, applied: &Applied, fps: f64) -> Option<(Arc<Project>, f64, f64)> {
    let (project, shot) = (base.project.as_ref()?, base.clip.as_ref()?);
    let length = (PLAYS * fps).round();
    let made = sample(project, vec![clip_of("shot", shot, shot.from, length)])?;
    let made = match applied {
        Applied::Lut(lut) => Arc::new(Project {
            luts: Some(vec![lut.clone()]),
            ..Project::clone(&made)
        }),
        _ => made,
    };
    let board = Board::new(&Timeline::new(&made));
    let plan = applied.put_on(&board, "shot").ok()?;
    let made = board.desk().draft(&plan.ops).ok()?;
    Some((made, 0.0, length))
}

fn with_transition(base: &Base, module: &str, fps: f64) -> Option<(Arc<Project>, f64, f64)> {
    let (project, (before, after)) = (base.project.as_ref()?, base.cut.as_ref()?);
    let info = transition_info(module)?;
    let length = (PLAYS * fps * 0.6).round();
    let length = length.clamp(info.least_frames, info.most_frames);
    let around = (length * 1.5).round();
    let before_from = before.from - around - length;
    let mut items = vec![
        clip_of("before", before, before_from, around),
        clip_of("after", after, after.from.max(length), around),
    ];
    items[1]["transitionIn"] = json!({ "module": module, "duration": length });
    let made = sample(project, items)?;
    Some((made, around - length / 2.0, length))
}

/// The clip the tiles of effects are drawn from and put on: one that is chosen, else the one at
/// the playhead.
pub fn chosen_clips<'a>(board: &'a Board, selected: &[Id], playhead: f64) -> Vec<&'a Clip> {
    let chosen = selected.iter().filter_map(|id| board.clip(id));
    let chosen: Vec<_> = chosen.filter(|clip| has_picture(clip)).collect();
    if !chosen.is_empty() {
        return chosen;
    }
    let main = board.main().map(|main| &board.lanes[main]);
    let mut clips = main.into_iter().flat_map(|lane| &lane.clips);
    let under = clips.find(|clip| clip.holds(playhead) && has_picture(clip));
    under.into_iter().collect()
}

pub fn is_drawable(item: &Item) -> bool {
    item.media.is_some()
}
