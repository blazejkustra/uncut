use uncut_compat::number::{round, to_text};
use uncut_model::timeline::gap_of;
use uncut_model::transition::overlaps;
use uncut_model::{Frame, Id, Item, JsonField, MediaKind, SetTransition, TimedModule};

use super::desk::{Desk, Spot};
use super::{Plan, Planned};
use crate::arrange::clear_transition;
use crate::source::known_length;

/// A transition Uncut draws, with how long it may be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TransitionInfo {
    pub module: &'static str,
    pub name: &'static str,
    pub least_frames: Frame,
    pub most_frames: Frame,
    pub default_seconds: f64,
}

const fn row(
    module: &'static str,
    name: &'static str,
    least_frames: Frame,
    most_frames: Frame,
    default_seconds: f64,
) -> TransitionInfo {
    TransitionInfo {
        module,
        name,
        least_frames,
        most_frames,
        default_seconds,
    }
}

pub const TRANSITIONS: [TransitionInfo; 28] = [
    row("transition.crossfade", "Crossfade", 2.0, 60.0, 0.5),
    row("transition.dip-to-black", "Dip to black", 4.0, 90.0, 0.8),
    row("transition.wipe", "Wipe", 4.0, 30.0, 0.5),
    row("transition.iris", "Iris", 6.0, 30.0, 0.5),
    row("transition.push-left", "Push", 4.0, 30.0, 0.5),
    row("transition.zoom", "Zoom", 4.0, 30.0, 0.5),
    row("transition.dip-to-white", "Dip to white", 4.0, 90.0, 0.8),
    row("transition.flash", "Flash", 2.0, 30.0, 0.3),
    row("transition.blur", "Blur", 6.0, 60.0, 0.5),
    row("transition.wipe-left", "Wipe left", 4.0, 30.0, 0.5),
    row("transition.wipe-up", "Wipe up", 4.0, 30.0, 0.5),
    row("transition.wipe-down", "Wipe down", 4.0, 30.0, 0.5),
    row("transition.push-right", "Push right", 4.0, 30.0, 0.5),
    row("transition.push-up", "Push up", 4.0, 30.0, 0.5),
    row("transition.push-down", "Push down", 4.0, 30.0, 0.5),
    row("transition.slide-left", "Slide left", 4.0, 30.0, 0.5),
    row("transition.slide-right", "Slide right", 4.0, 30.0, 0.5),
    row("transition.slide-up", "Slide up", 4.0, 30.0, 0.5),
    row("transition.slide-down", "Slide down", 4.0, 30.0, 0.5),
    row("transition.circle-close", "Circle close", 6.0, 30.0, 0.5),
    row("transition.clock", "Clock wipe", 6.0, 30.0, 0.5),
    row("transition.split", "Split", 4.0, 30.0, 0.5),
    row(
        "transition.split-horizontal",
        "Split horizontal",
        4.0,
        30.0,
        0.5,
    ),
    row("transition.box", "Box", 4.0, 30.0, 0.5),
    row("transition.diamond", "Diamond", 6.0, 30.0, 0.5),
    row("transition.diagonal", "Diagonal", 4.0, 30.0, 0.5),
    row("transition.blinds", "Blinds", 6.0, 30.0, 0.5),
    row("transition.zoom-out", "Zoom out", 4.0, 30.0, 0.5),
];

pub fn transition_info(module: &str) -> Option<&'static TransitionInfo> {
    TRANSITIONS.iter().find(|info| info.module == module)
}

/// "Crossfade", or what is left of the id of one Uncut doesn't draw.
pub fn transition_name(module: &str) -> &str {
    let own = module.strip_prefix("transition.").unwrap_or(module);
    transition_info(module).map_or(own, |info| info.name)
}

impl TransitionInfo {
    pub(super) fn default_frames(&self, fps: f64) -> Frame {
        let frames = round(self.default_seconds * fps);
        frames.max(self.least_frames).min(self.most_frames)
    }
}

/// How long a transition may be at a cut, in frames.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CutLimits {
    pub least: Frame,
    pub most: Frame,
}

/// Where two clips of the main track meet.
#[derive(Clone, Debug, PartialEq)]
pub struct Cut {
    /// The clip after it, which a transition here belongs to.
    pub item: Id,
    pub previous: Id,
    pub index: usize,
    pub frame: Frame,
}

/// Whether a transition can be put on a cut.
#[derive(Clone, Debug, PartialEq)]
pub enum CutFit {
    Fits {
        most: Frame,
        /// The length asked for is more than that.
        is_shortened: bool,
    },
    Misfit {
        /// A few words for a tile.
        short: String,
        problem: String,
    },
}

/// Why a cut can't take a transition.
enum Obstacle {
    NoCut(&'static str),
    ShortClips(String),
    ShortFootage(String),
}

impl Obstacle {
    fn into_sentence(self) -> String {
        match self {
            Self::NoCut(why) => why.to_owned(),
            Self::ShortClips(why) | Self::ShortFootage(why) => why,
        }
    }
}

/// "0.5 s"
pub fn seconds_label(frames: Frame, fps: f64) -> String {
    format!("{} s", to_text(round(frames / fps * 100.0) / 100.0))
}

impl Desk {
    /// The cuts of the main track in time order. Clips with a gap between them don't meet.
    pub fn cuts(&self) -> Vec<Cut> {
        let main = self.main_lane();
        let spots = main.into_iter().flat_map(|lane| self.spots_on(lane));
        let cuts = spots
            .filter(|spot| gap_of(spot.item) == 0.0)
            .filter_map(|spot| {
                Some(Cut {
                    item: spot.item.id.clone(),
                    previous: spot.previous()?.id.clone(),
                    index: spot.index,
                    frame: spot.start,
                })
            });
        cuts.collect()
    }

    /// The cut nearest to a frame, the earlier one of two.
    pub fn nearest_cut(&self, frame: Frame) -> Option<Cut> {
        let distance = |cut: &Cut| (cut.frame - frame).abs();
        let cuts = self.cuts().into_iter();
        cuts.min_by(|one, other| distance(one).total_cmp(&distance(other)))
    }

    /// How long a transition into a main clip may be: as the module allows, at most half the
    /// shorter clip, and with enough media past the cut when the clips overlap.
    pub fn transition_limits(&self, item: &str, module: &str) -> Result<CutLimits, String> {
        self.limits_at_cut(item, module)
            .map_err(Obstacle::into_sentence)
    }

    fn limits_at_cut(&self, item: &str, module: &str) -> Result<CutLimits, Obstacle> {
        let spot = self.find(item).filter(Spot::is_main);
        let spot = spot.ok_or(Obstacle::NoCut(BETWEEN_CLIPS))?;
        let previous = spot.previous().ok_or(Obstacle::NoCut(NOTHING_BEFORE))?;
        if gap_of(spot.item) > 0.0 {
            return Err(Obstacle::NoCut(
                "There's a gap before this clip: close it (move the clip up to the one before) to put a transition here.",
            ));
        }
        let info = transition_info(module);
        let name = transition_name(module).to_lowercase();
        let least = info.map_or(1.0, |info| info.least_frames);
        let shorter = f64::min(previous.duration, spot.item.duration);
        let mut most = info.map_or(f64::INFINITY, |info| info.most_frames);
        most = most.min((shorter / 2.0).floor());
        if most < least {
            return Err(Obstacle::ShortClips(format!(
                "The clips at this cut are too short for a {name}: both need at least {} frames.",
                to_text(2.0 * least)
            )));
        }
        if overlaps(module) {
            let before = self.spare_before(spot.item);
            let after = self.spare_after(previous);
            most = most.min(2.0 * before).min(2.0 * after);
            if most < least {
                let short = if before < after {
                    format!("\"{item}\" starts at the beginning of its footage")
                } else {
                    format!("\"{}\" ends at the end of its footage", previous.id)
                };
                return Err(Obstacle::ShortFootage(format!(
                    "Not enough footage for a {name} here: {short}. Trim the clips at this cut, or use Dip to black."
                )));
            }
        }
        Ok(CutLimits { least, most })
    }

    /// The frames of video before an item's first. Endless for anything else.
    pub(super) fn spare_before(&self, item: &Item) -> Frame {
        let is_video = self
            .media_of(item)
            .is_some_and(|media| media.kind == MediaKind::Video);
        if is_video {
            f64::max(0.0, item.in_frame.unwrap_or(0.0))
        } else {
            f64::INFINITY
        }
    }

    pub(super) fn spare_after(&self, item: &Item) -> Frame {
        let video = self.media_of(item);
        let video = video.filter(|media| media.kind == MediaKind::Video);
        let length = video.and_then(known_length);
        length.map_or(f64::INFINITY, |length| {
            f64::max(0.0, length - item.in_frame.unwrap_or(0.0) - item.duration)
        })
    }

    /// Puts a transition on the cut before a main clip, or changes the one there. Without a length
    /// it keeps the one it has, or gets the module's own; it's always held to what fits.
    pub fn set_transition(&self, item: &str, module: &str, duration: Option<Frame>) -> Planned {
        let spot = self.cut_before(item)?;
        let limits = self.transition_limits(item, module)?;
        let before = spot.item.transition_in.as_ref();
        let own = transition_info(module).map(|info| info.default_frames(self.fps()));
        let wanted = duration.or(before.map(|before| before.duration)).or(own);
        let wanted = round(wanted.unwrap_or(limits.least));
        let duration = wanted.max(limits.least).min(limits.most);
        let name = transition_name(module).to_lowercase();
        let summary = match before {
            None => format!("Added {name}"),
            Some(before) if before.module != module => format!("Changed transition to {name}"),
            Some(before) if before.duration == duration => return Ok(Plan::default()),
            Some(_) => format!(
                "Changed transition to {}",
                seconds_label(duration, self.fps())
            ),
        };
        let transition = TimedModule::new(module.to_owned(), duration).to_value();
        let op = SetTransition::new(item.to_owned(), transition);
        Ok(Plan::new(vec![op.into()], summary))
    }

    /// What to say when a transition gets fewer frames than asked for, with why.
    pub fn shortened_note(&self, item: &str, module: &str, wanted: Frame) -> Option<String> {
        let limits = self.transition_limits(item, module).ok()?;
        if round(wanted) <= limits.most {
            return None;
        }
        let spot = self.find(item)?;
        let shorter = f64::min(spot.previous()?.duration, spot.item.duration);
        let info = transition_info(module);
        let why = match info {
            Some(info) if limits.most == info.most_frames => {
                format!("a {} can't be longer", info.name.to_lowercase())
            }
            _ if limits.most == (shorter / 2.0).floor() => "that's half of the shorter clip".into(),
            _ => "the clips have no more to give".to_owned(),
        };
        let frames = if limits.most == 1.0 {
            "frame"
        } else {
            "frames"
        };
        Some(format!("{} {frames}: {why}.", to_text(limits.most)))
    }

    pub fn remove_transition(&self, item: &str) -> Planned {
        let spot = self.cut_before(item)?;
        let Some(before) = &spot.item.transition_in else {
            return Ok(Plan::default());
        };
        let name = transition_name(&before.module).to_lowercase();
        Ok(Plan::new(
            vec![clear_transition(item)],
            format!("Removed {name}"),
        ))
    }

    /// The length of the transition at a cut when one of its edges is dragged to `frame`: it stays
    /// centred on the cut.
    pub fn stretch_transition(&self, item: &str, frame: Frame) -> Planned {
        let spot = self.cut_before(item)?;
        let Some(transition) = &spot.item.transition_in else {
            return Ok(Plan::default());
        };
        let length = f64::max(1.0, round(2.0 * (frame - spot.start).abs()));
        self.set_transition(item, &transition.module, Some(length))
    }

    pub(super) fn cut_before(&self, item: &str) -> Result<Spot<'_>, String> {
        let spot = self.find(item).filter(Spot::is_main).ok_or(BETWEEN_CLIPS)?;
        let previous = spot.previous().ok_or(NOTHING_BEFORE)?;
        spot.check_unlocked()?;
        if previous.locked == Some(true) {
            return Err("The clip before this cut is locked.".to_owned());
        }
        Ok(spot)
    }

    /// Whether a transition of `wanted` frames goes on the cut before a main clip.
    pub fn cut_fit(&self, item: &str, module: &str, wanted: Option<Frame>) -> CutFit {
        let obstacle = match self.limits_at_cut(item, module) {
            Ok(limits) => {
                return CutFit::Fits {
                    most: limits.most,
                    is_shortened: wanted.is_some_and(|wanted| wanted > limits.most),
                };
            }
            Err(obstacle) => obstacle,
        };
        let short = match &obstacle {
            Obstacle::ShortClips(_) => Some("Clips too short".to_owned()),
            Obstacle::ShortFootage(_) => self.missing_footage(item, module),
            Obstacle::NoCut(_) => None,
        };
        CutFit::Misfit {
            short: short.unwrap_or_else(|| "Doesn't fit here".to_owned()),
            problem: obstacle.into_sentence(),
        }
    }

    fn missing_footage(&self, item: &str, module: &str) -> Option<String> {
        let info = transition_info(module)?;
        let spot = self.find(item)?;
        let have = f64::min(
            self.spare_before(spot.item),
            self.spare_after(spot.previous()?),
        );
        let need = f64::max(1.0, (info.least_frames / 2.0).ceil() - have);
        Some(format!(
            "Needs {} more footage",
            seconds_label(need, self.fps())
        ))
    }
}

const BETWEEN_CLIPS: &str = "Transitions go between two clips on the main track.";
const NOTHING_BEFORE: &str = "The first clip on the main track has nothing to transition from.";
