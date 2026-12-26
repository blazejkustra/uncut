use std::sync::Arc;

use uncut_compat::number::{round, to_text};
use uncut_model::{Frame, Id, Item, ItemType, MediaKind, RollEdit, SlipItem};

use super::desk::{Desk, Spot};
use super::{GONE, Plan, Planned};

/// A slip or a roll, with what its tip says and where that points.
#[derive(Clone, Debug, PartialEq)]
pub struct Shifted {
    pub plan: Plan,
    pub at: Frame,
    pub tip: String,
}

/// How far an item slips, in its own frames.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlipLimits {
    /// 0 or less: towards earlier frames of its media.
    pub earliest: Frame,
    /// 0 or more. Endless in a loop, a held clip and a media of unknown length.
    pub latest: Frame,
}

/// What of its media an item can play.
struct Supply {
    /// It plays from a point in time.
    is_timed: bool,
    /// The length of the media, when the item can run out of it.
    length: Option<Frame>,
}

impl Desk {
    fn supply_of(&self, item: &Item) -> Supply {
        let media = self.media_of(item);
        let is_timed = match media {
            Some(media) => media.kind != MediaKind::Image,
            None => item.in_frame.is_some(),
        };
        let holds = item.item_type == ItemType::Clip && item.hold == Some(true);
        let goes_on = item.loops == Some(true) || holds;
        let probe = media.and_then(|media| media.probe.as_ref());
        let length = probe.and_then(|probe| probe.frames);
        Supply {
            is_timed,
            length: length.filter(|_| is_timed && !goes_on),
        }
    }

    pub fn slip_limits(&self, item: &str) -> Result<SlipLimits, String> {
        let spot = self.editable(item)?;
        let item = spot.item;
        let supply = self.supply_of(item);
        let is_played = matches!(item.item_type, ItemType::Clip | ItemType::Audio);
        let has_media = item.media.as_ref().is_some_and(|media| !media.is_empty());
        if !supply.is_timed || !has_media || !is_played {
            return Err("Only clips and sounds with video or audio slip.".to_owned());
        }
        let limits = SlipLimits {
            earliest: f64::min(0.0, -earlier(item)),
            latest: f64::max(0.0, later(item, &supply)),
        };
        if limits.earliest == 0.0 && limits.latest == 0.0 {
            return Err(
                "This clip already shows all its media: trim it to have frames to slip.".to_owned(),
            );
        }
        Ok(limits)
    }

    /// Shows other frames of the media over the same stretch of the timeline: later ones when
    /// `frames` is positive, as far as the media goes.
    pub fn slip(&self, item: &str, frames: Frame) -> Planned<Shifted> {
        let limits = self.slip_limits(item)?;
        let spot = self.editable(item)?;
        let by = round(frames).max(limits.earliest).min(limits.latest) + 0.0;
        let plan = if by == 0.0 {
            Plan::default()
        } else {
            let op = SlipItem::new(item.to_owned(), by);
            Plan::new(vec![op.into()], format!("Slip {item}"))
        };
        Ok(Shifted {
            plan,
            at: spot.start,
            tip: format!("Slip {}", signed(by)),
        })
    }

    /// `slip` for a pointer that pulls the picture along: to the right shows earlier frames.
    pub fn slip_by_drag(&self, item: &str, by: Frame) -> Planned<Shifted> {
        self.slip(item, -round(by))
    }

    /// The item whose end a roll moves when it's pressed: this one, or on its left half the one
    /// that ends where it starts.
    pub fn roll_target(&self, item: &str, on_left_half: bool) -> Id {
        let before = self.find(item).filter(|_| on_left_half);
        let before = before.and_then(|spot| before_cut(&spot));
        before.unwrap_or_else(|| item.to_owned())
    }

    /// Moves the cut after an item, as far as both items keep a frame and stay in their media.
    pub fn roll(&self, item: &str, by: Frame) -> Planned<Shifted> {
        let spot = self.find(item).ok_or(GONE)?;
        let after = spot.touching().and_then(|next| self.find(&next.id));
        let after = after.ok_or(
            "Roll moves a cut between two items that touch: there's no item right after this one.",
        )?;
        spot.check_unlocked()?;
        after.check_unlocked()?;
        let (before, next) = (spot.item, after.item);
        let latest = f64::min(next.duration - 1.0, later(before, &self.supply_of(before)));
        let into = if self.supply_of(next).is_timed {
            -earlier(next)
        } else {
            f64::NEG_INFINITY
        };
        let earliest = f64::max(1.0 - before.duration, into);
        let by = round(by).max(earliest.min(0.0)).min(latest.max(0.0)) + 0.0;
        let plan = if by == 0.0 {
            Plan::default()
        } else {
            let op = RollEdit::new(item.to_owned(), by);
            Plan::new(vec![op.into()], format!("Roll the cut after {item}"))
        };
        Ok(Shifted {
            plan,
            at: after.start + by,
            tip: format!("Cut {}", signed(by)),
        })
    }
}

fn before_cut(spot: &Spot) -> Option<Id> {
    if spot.is_main() {
        return spot.previous().map(|item| item.id.clone());
    }
    let ends_there = |item: &&Arc<Item>| item.start.unwrap_or(0.0) + item.duration == spot.start;
    let before = spot.track.items.iter().find(ends_there)?;
    Some(before.id.clone())
}

/// The frames of its media before an item, in its own frames.
fn earlier(item: &Item) -> Frame {
    (item.in_frame.unwrap_or(0.0) / item.speed.unwrap_or(1.0)).floor()
}

fn later(item: &Item, supply: &Supply) -> Frame {
    supply.length.map_or(f64::INFINITY, |length| {
        let rest = length - item.in_frame.unwrap_or(0.0);
        (rest / item.speed.unwrap_or(1.0) - item.duration).floor()
    })
}

fn signed(frames: Frame) -> String {
    let sign = if frames > 0.0 { "+" } else { "" };
    let unit = if frames.abs() == 1.0 {
        "frame"
    } else {
        "frames"
    };
    format!("{sign}{} {unit}", to_text(frames))
}

#[cfg(test)]
mod tests {
    use super::signed;

    #[test]
    fn a_tip_names_its_frames() {
        assert_eq!(signed(1.0), "+1 frame");
        assert_eq!(signed(-1.0), "-1 frame");
        assert_eq!(signed(0.0), "0 frames");
    }
}
