use uncut_compat::number::to_fixed;
use uncut_model::{Frame, Id, Item, ItemType, MediaKind, SplitItem};

use super::desk::{Desk, Spot, try_sentence};
use super::fields::Fields;
use super::{Plan, Planned};
use crate::arrange::{taken_ids, unique_id};
use crate::source::known_length;

/// Another media for a stretch of an item.
#[derive(Clone, Copy, Debug)]
pub struct Replacement<'a> {
    pub item: &'a str,
    /// Frames of the timeline inside the item, [from, to).
    pub from: Frame,
    pub to: Frame,
    pub media: &'a str,
    /// The frame of the media it starts with.
    pub media_from: Frame,
    /// The id of the piece when it's cut off the start of the item.
    pub id: Option<&'a str>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Replaced {
    pub plan: Plan,
    /// The item that plays the other media.
    pub piece: Id,
}

impl Desk {
    /// Plays another media in a stretch of a clip or a sound. It's cut out of the item, keeps the
    /// item's look, and nothing on the timeline moves.
    pub fn replace_range(&self, with: &Replacement) -> Planned<Replaced> {
        let spot = self.find(with.item);
        let spot = spot.ok_or_else(|| format!("There's no item \"{}\".", with.item))?;
        let item = spot.item;
        if !matches!(item.item_type, ItemType::Clip | ItemType::Audio) {
            return Err("Only a clip's or an audio item's piece can be replaced.".to_owned());
        }
        spot.check_unlocked()?;
        let media = self.media(with.media);
        let media = media.ok_or_else(|| format!("There's no media \"{}\".", with.media))?;
        match (item.item_type, media.kind) {
            (ItemType::Clip, MediaKind::Audio) => {
                return Err("A clip's piece needs a video or a picture, not a sound.".to_owned());
            }
            (ItemType::Audio, MediaKind::Image) => {
                return Err("A sound's piece needs a sound or a video with sound.".to_owned());
            }
            _ => {}
        }
        check_stretch(&spot, with)?;
        let length = with.to - with.from;
        let is_picture = media.kind == MediaKind::Image;
        let known = known_length(media).filter(|_| !is_picture);
        if let Some(frames) = known.filter(|frames| with.media_from + length > *frames) {
            return Err(format!(
                "{} is {frames} frames long: from frame {} it can't fill {length} frames. Start it at frame {} or earlier.",
                media.name,
                with.media_from,
                f64::max(0.0, frames - length),
            ));
        }
        let mut taken = taken_ids(self.project());
        if let Some(id) = with.id.filter(|id| taken.contains(*id)) {
            return Err(format!("The id {id} is taken."));
        }

        let mut ops = Vec::new();
        let mut piece = item.id.clone();
        if with.from > spot.start {
            let id = with.id.map(str::to_owned);
            piece = id.unwrap_or_else(|| unique_id(&item.id, &mut taken));
            let at = with.from - spot.start;
            ops.push(SplitItem::new(item.id.clone(), at, piece.clone()).into());
        }
        if with.to < spot.end() {
            let rest = unique_id(&item.id, &mut taken);
            ops.push(SplitItem::new(piece.clone(), length, rest).into());
        }
        let set = Fields::new()
            .text("media", &media.id)
            .when(is_picture, |fields| fields.null("in"))
            .when(!is_picture, |fields| fields.number("in", with.media_from))
            .null("speed")
            .null("keepPitch")
            .null("loop")
            .null("hold")
            .null("name");
        ops.push(set.update(&piece));
        try_sentence(self.project(), &ops)?;
        let seconds = to_fixed(length / self.fps(), 1);
        Ok(Replaced {
            plan: Plan::new(ops, format!("Replaced {seconds} s with {}", media.name)),
            piece,
        })
    }

    /// Plays another media between In and Out: in the selected clip or sound when they are inside
    /// it, else in the main clip they are inside.
    pub fn replace_marks(
        &self,
        media: &str,
        marks: (Option<Frame>, Option<Frame>),
        selected: Option<&str>,
        media_from: Frame,
    ) -> Planned<Replaced> {
        let (Some(from), Some(to)) = marks else {
            return Err(NO_MARKS.to_owned());
        };
        if to <= from {
            return Err(NO_MARKS.to_owned());
        }
        let holds = |spot: &Spot| spot.start <= from && to <= spot.end();
        let is_media = |item: &Item| matches!(item.item_type, ItemType::Clip | ItemType::Audio);
        let selected = selected.and_then(|id| self.find(id));
        let selected = selected.filter(|spot| is_media(spot.item) && holds(spot));
        let on_main = || {
            let is_clip = |spot: &Spot| spot.is_main() && spot.item.item_type == ItemType::Clip;
            self.spots().find(|spot| is_clip(spot) && holds(spot))
        };
        let target = selected.or_else(on_main).ok_or(
            "In to Out isn't inside one clip: select the clip or sound to replace a piece of, with In and Out inside it.",
        )?;
        self.replace_range(&Replacement {
            item: &target.item.id,
            from,
            to,
            media,
            media_from,
            id: None,
        })
    }
}

const NO_MARKS: &str = "Set In and Out on the timeline first (I and O): the piece to replace.";

fn check_stretch(spot: &Spot, with: &Replacement) -> Result<(), String> {
    let is_whole = |frame: Frame| frame.is_finite() && frame.fract() == 0.0;
    if !is_whole(with.from) || !is_whole(with.to) {
        return Err("from and to are whole timeline frames.".to_owned());
    }
    if with.from < spot.start || with.to > spot.end() || with.to <= with.from {
        return Err(format!(
            "The piece must be inside the item: frames {} to {}.",
            spot.start,
            spot.end()
        ));
    }
    if !is_whole(with.media_from) || with.media_from < 0.0 {
        return Err("in is a whole frame of the media, from 0.".to_owned());
    }
    Ok(())
}
