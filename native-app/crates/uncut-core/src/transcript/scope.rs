use std::collections::HashSet;

use uncut_model::{Id, Item, ItemType, MediaKind};

use crate::links::SoundParts;
use crate::plan::{Desk, Spot};
use crate::source::media_of;

/// What is read and cut together for an item that isn't heard through the main track.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TranscriptScope {
    /// The media whose words these are.
    pub media: Id,
    /// The items that play it there, in timeline order.
    pub items: Vec<Id>,
    /// The item that says the words of the one asked about.
    pub anchor: Id,
}

/// Finds out which items say what.
pub(super) struct Speakers<'a> {
    desk: &'a Desk,
    parts: SoundParts<'a>,
}

impl Desk {
    /// The item whose sound is the speech of this one: its microphone, itself, or what it's linked to
    /// or grouped with.
    pub fn speech_item(&self, item: &Item) -> Option<&Item> {
        let own = self.find(&item.id)?.item;
        Speakers::new(self).of(own)
    }

    /// None for an item that is on the main track or linked to it.
    pub fn transcript_scope(&self, item: &str) -> Option<TranscriptScope> {
        Speakers::new(self).scope(item)
    }
}

impl<'a> Speakers<'a> {
    pub fn new(desk: &'a Desk) -> Self {
        Self {
            desk,
            parts: SoundParts::new(&desk.project().tracks),
        }
    }

    pub fn of(&self, item: &'a Item) -> Option<&'a Item> {
        let parts = self.parts.of(item);
        let is_other = |part: &&&Item| part.media != item.media && self.sounds(part);
        if let Some(part) = parts.iter().find(is_other) {
            return Some(part);
        }
        if matches!(item.item_type, ItemType::Clip | ItemType::Audio) && self.sounds(item) {
            return Some(item);
        }
        parts.into_iter().find(|part| self.sounds(part))
    }

    fn sounds(&self, item: &Item) -> bool {
        media_of(self.desk.project(), item).is_some_and(|media| {
            let probe = media.probe.as_ref();
            let has_audio = probe.is_some_and(|probe| probe.has_audio == Some(true));
            media.kind == MediaKind::Audio || (media.kind != MediaKind::Image && has_audio)
        })
    }

    pub fn scope(&self, item: &str) -> Option<TranscriptScope> {
        let asked = self.desk.find(item)?;
        let is_on_main = |id: &str| self.desk.mates(id).any(|mate| mate.is_main());
        if asked.is_main() || is_on_main(item) {
            return None;
        }
        let speaker = self.of(asked.item)?;
        let media = speaker.media.as_ref().filter(|media| !media.is_empty())?;
        if is_on_main(&speaker.id) {
            return None;
        }
        let speaker = self.desk.find(&speaker.id)?;
        let mut items = self.playing_with(&speaker, media);
        items.sort_by(|a, b| a.start.total_cmp(&b.start));
        Some(TranscriptScope {
            media: media.clone(),
            items: items.iter().map(|spot| spot.item.id.clone()).collect(),
            anchor: speaker.item.id.clone(),
        })
    }

    /// What plays the media on the speaker's track or in a group with something there.
    fn playing_with(&self, speaker: &Spot, media: &Id) -> Vec<Spot<'a>> {
        let plays = |spot: &Spot| {
            matches!(spot.item.item_type, ItemType::Clip | ItemType::Audio)
                && spot.item.media.as_ref() == Some(media)
        };
        let playing: Vec<_> = self.desk.spots().filter(plays).collect();
        let is_beside = |spot: &&Spot| spot.lane == speaker.lane;
        let beside = playing.iter().filter(is_beside);
        let groups: HashSet<_> = beside
            .filter_map(|spot| spot.item.group.as_ref())
            .filter(|group| !group.is_empty())
            .collect();
        let belongs = |spot: &Spot| {
            let group = spot.item.group.as_ref();
            !spot.is_main()
                && (spot.lane == speaker.lane || group.is_some_and(|group| groups.contains(group)))
        };
        playing.iter().copied().filter(belongs).collect()
    }
}
