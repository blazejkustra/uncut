//! The moves of an item: in, out and in a loop.

use std::f64::consts::TAU;

use uncut_compat::number::{pow, round};
use uncut_maths::{Ease, mix};
use uncut_model::{Canvas, Frame, Item, ItemType, KeyEase, Object, TimedModule};

use crate::keys::{KeyProperty, eased, value_at};
use crate::text::markup::{character_count, word_count};

/// How far a rise comes from, as a share of the canvas's height.
const RISE: f64 = 0.04;
/// How far a slide comes from, as a share of the canvas's width.
const SLIDE: f64 = 0.05;
/// How high a bounce falls from, as a share of the canvas's height.
const BOUNCE: f64 = 0.08;
/// The strongest blur, in % of the canvas's height.
const BLUR: f64 = 2.5;
const ZOOM_FROM: f64 = 0.7;
const POP_FROM: f64 = 0.4;
/// The growth of a pulse.
const PULSE: f64 = 0.08;
/// The largest tilt of a wiggle, in degrees.
const WIGGLE: f64 = 4.0;
/// Keeps a character that is due exactly now from being a rounding error late.
const DUE: f64 = 1e-9;

/// What the moves of an item add to it at a frame, beside its opacity.
#[derive(Clone, Debug, PartialEq)]
pub struct Motion {
    /// Canvas pixels to the right.
    pub dx: f64,
    /// Canvas pixels down.
    pub dy: f64,
    /// The share of the box that shows, from its left edge.
    pub reveal: f64,
    /// About the middle of its box.
    pub scale: f64,
    /// Where keys put a text's box, in place of its transform.
    pub keyed_x: Option<f64>,
    pub keyed_y: Option<f64>,
    /// Of a text, in place of its transform's.
    pub keyed_opacity: Option<f64>,
    /// None when every word is there.
    pub words: Option<WordMotion>,
    /// How many characters of a text show. None when all do.
    pub characters: Option<usize>,
    /// The radius of a blur in % of the canvas's height.
    pub blur: Option<f64>,
    /// Degrees added to its rotation.
    pub rotate: Option<f64>,
    /// An opacity that isn't a straight ramp, so it isn't in the item's own.
    pub fade: f64,
}

impl Default for Motion {
    fn default() -> Self {
        Self {
            dx: 0.0,
            dy: 0.0,
            reveal: 1.0,
            scale: 1.0,
            keyed_x: None,
            keyed_y: None,
            keyed_opacity: None,
            words: None,
            characters: None,
            blur: None,
            rotate: None,
            fade: 1.0,
        }
    }
}

/// The words of a text on their way in or out.
#[derive(Clone, Debug, PartialEq)]
pub struct WordMotion {
    /// 0 (not there) to 1 (arrived), for each word.
    pub progress: Vec<f64>,
    pub style: WordStyle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WordStyle {
    Pop,
    Fade,
    Rise,
}

/// Which ends of an item a transition blends, so that its own moves there don't play.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BlendedEnds {
    pub start: bool,
    pub end: bool,
}

/// The opacity and the motion of an item's moves, `local` frames from its start.
pub fn moves_at(item: &Item, local: Frame, canvas: &Canvas, blended: BlendedEnds) -> (f64, Motion) {
    let last_frame = item.duration - 1.0;
    let at = local.min(last_frame).max(0.0);
    let slot = |name: &str| {
        let animation = item.animation.as_ref()?.get(name)?;
        (animation.duration > 0.0).then_some(animation)
    };
    let mut state = Moving {
        text: item.text.as_deref(),
        is_posed: item.text.is_some()
            || matches!(item.item_type, ItemType::Graphic | ItemType::Component),
        canvas,
        opacity: 1.0,
        blur: 0.0,
        rotate: 0.0,
        motion: Motion::default(),
    };
    if let Some(into) = slot("in").filter(|into| !blended.start && at < into.duration) {
        state.play(into, at / into.duration, Way::In);
    }
    if let Some(out) = slot("out").filter(|out| !blended.end && last_frame - at < out.duration) {
        state.play(out, (last_frame - at) / out.duration, Way::Out);
    }
    if let Some(again) = slot("loop") {
        state.play_loop(again, at);
    }
    state.apply_keys(item, at);
    state.finish()
}

#[derive(Clone, Copy, PartialEq)]
enum Way {
    In,
    Out,
}

struct Moving<'a> {
    text: Option<&'a str>,
    /// Drawn whole, so it can also grow, turn and blur. Footage only fades.
    is_posed: bool,
    canvas: &'a Canvas,
    opacity: f64,
    blur: f64,
    rotate: f64,
    motion: Motion,
}

impl Moving<'_> {
    /// Plays a move at `share`: 0 is gone, 1 is there. On its way out it goes from 1 to 0.
    fn play(&mut self, animation: &TimedModule, share: f64, way: Way) {
        let share = share.clamp(0.0, 1.0);
        let params = Params(animation.params.as_ref());
        let arrived = params.ease(share, |share| Ease::Out.at(share));
        let away = match way {
            Way::In => 1.0 - arrived,
            Way::Out => arrived - 1.0,
        };
        let motion = &mut self.motion;
        match (animation.module.as_str(), self.text) {
            ("move.fade", _) => self.opacity *= share,
            ("move.rise", _) => {
                self.opacity *= share;
                motion.dy += away * self.canvas.height * RISE;
            }
            ("move.slide-left", _) => {
                self.opacity *= share;
                motion.dx += away * self.canvas.width * SLIDE;
            }
            ("move.wipe", _) => motion.reveal = motion.reveal.min(arrived.clamp(0.0, 1.0)),
            ("move.zoom", _) if self.is_posed => {
                motion.scale *= zoom_scale(params, share, way);
                if params.get("fade").and_then(|fade| fade.as_bool()) != Some(false) {
                    self.opacity *= share;
                }
            }
            ("move.word-by-word", Some(text)) => motion.play_words(text, params, share, way),
            ("move.typewriter", Some(text)) => {
                let shown = (share * character_count(text) as f64 + DUE) as usize;
                let before = motion.characters.unwrap_or(usize::MAX);
                motion.characters = Some(before.min(shown));
            }
            ("move.bounce", _) if self.is_posed => {
                self.opacity *= share;
                motion.dy -= (1.0 - params.ease(share, bounce)) * self.canvas.height * BOUNCE;
            }
            ("move.blur", _) if self.is_posed => {
                self.opacity *= share;
                self.blur += (1.0 - arrived).max(0.0) * BLUR;
            }
            ("move.scale", _) if self.is_posed => motion.scale *= arrived.max(0.0),
            ("move.pop", _) if self.is_posed => {
                let scale = POP_FROM + (1.0 - POP_FROM) * params.ease(share, overshoot);
                motion.scale *= scale.max(0.0);
                motion.fade *= (share * 3.0).min(1.0);
            }
            _ => {}
        }
    }

    fn play_loop(&mut self, animation: &TimedModule, at: Frame) {
        if !self.is_posed {
            return;
        }
        let params = Params(animation.params.as_ref());
        let angle = TAU * (at % animation.duration) / animation.duration;
        match animation.module.as_str() {
            "move.pulse" => {
                let growth = params.number("amount").unwrap_or(PULSE);
                self.motion.scale *= 1.0 + growth * (1.0 - libm::cos(angle)) / 2.0;
            }
            "move.wiggle" => {
                let tilt = params.number("amount").unwrap_or(WIGGLE);
                self.rotate += tilt * libm::sin(angle);
            }
            _ => {}
        }
    }

    /// The keys of a text. Those of a clip or a component are in its box.
    fn apply_keys(&mut self, item: &Item, at: Frame) {
        if self.text.is_some() {
            self.motion.apply_keys(item, at, self.canvas.fps);
        }
    }

    fn finish(self) -> (f64, Motion) {
        let thousandths = |value: f64| round(value * 1000.0) / 1000.0;
        let mut motion = self.motion;
        motion.blur = (self.blur > 0.0).then(|| thousandths(self.blur));
        motion.rotate = (self.rotate != 0.0).then(|| thousandths(self.rotate));
        motion.words = motion
            .words
            .filter(|words| words.progress.iter().any(|progress| *progress < 1.0));
        let all = self.text.map_or(0, character_count);
        motion.characters = motion.characters.filter(|shown| *shown < all);
        (self.opacity, motion)
    }
}

impl Motion {
    pub(crate) fn apply_keys(&mut self, item: &Item, at: Frame, fps: f64) {
        let keyed = |property| value_at(item.keys.as_deref(), property, at, fps);
        self.keyed_x = keyed(KeyProperty::X);
        self.keyed_y = keyed(KeyProperty::Y);
        self.keyed_opacity = keyed(KeyProperty::Opacity);
        self.scale *= keyed(KeyProperty::Scale).unwrap_or(1.0);
    }

    fn play_words(&mut self, text: &str, params: Params, share: f64, way: Way) {
        let progress = word_progress(word_count(text), share, way);
        match &mut self.words {
            Some(words) => {
                for (word, next) in words.progress.iter_mut().zip(progress) {
                    *word = word.min(next);
                }
            }
            None => {
                let style = match params.text("style") {
                    Some("fade") => WordStyle::Fade,
                    Some("rise") => WordStyle::Rise,
                    _ => WordStyle::Pop,
                };
                self.words = Some(WordMotion { progress, style });
            }
        }
    }
}

/// The params of a move.
#[derive(Clone, Copy)]
struct Params<'a>(Option<&'a Object>);

impl<'a> Params<'a> {
    fn get(self, key: &str) -> Option<&'a serde_json::Value> {
        self.0?.get(key)
    }

    fn number(self, key: &str) -> Option<f64> {
        self.get(key)?.as_f64()
    }

    fn text(self, key: &str) -> Option<&'a str> {
        self.get(key)?.as_str()
    }

    /// Eases a share the way the params say, else the move's own way.
    fn ease(self, share: f64, own: fn(f64) -> f64) -> f64 {
        match self.text("ease").and_then(KeyEase::parse) {
            Some(ease) => eased(ease, share),
            None => own(share),
        }
    }
}

/// Words arrive one after another, and leave from the first to the last.
fn word_progress(count: usize, share: f64, way: Way) -> Vec<f64> {
    let arrived = share * count as f64;
    let turn = |word: usize| match way {
        Way::In => word,
        Way::Out => count - 1 - word,
    };
    (0..count)
        .map(|word| (arrived - turn(word) as f64).clamp(0.0, 1.0))
        .collect()
}

fn zoom_scale(params: Params, share: f64, way: Way) -> f64 {
    let away = params
        .number("scale")
        .filter(|scale| *scale > 0.0)
        .unwrap_or(ZOOM_FROM);
    let ease = |share| params.ease(share, |share| Ease::Out.at(share));
    match way {
        Way::In => mix(away, 1.0, ease(share)),
        Way::Out => mix(1.0, away, ease(1.0 - share)),
    }
}

/// Goes a little past 1 and comes back.
fn overshoot(share: f64) -> f64 {
    const PAST: f64 = 1.70158;
    1.0 + (PAST + 1.0) * pow(share - 1.0, 3.0) + PAST * pow(share - 1.0, 2.0)
}

/// Lands, and bounces three times, lower each time.
fn bounce(share: f64) -> f64 {
    const GRAVITY: f64 = 7.5625;
    const LANDING: f64 = 1.0 / 2.75;
    let hop = |middle: f64, floor: f64| {
        let share = share - middle * LANDING;
        GRAVITY * share * share + floor
    };
    if share < LANDING {
        hop(0.0, 0.0)
    } else if share < 2.0 * LANDING {
        hop(1.5, 0.75)
    } else if share < 2.5 * LANDING {
        hop(2.25, 0.9375)
    } else {
        hop(2.625, 0.984375)
    }
}
