use std::collections::HashSet;
use std::sync::Arc;

use uncut_model::{Frame, Id, Item, Op, Track, TrackKind};

use super::fields::NewTrack;
use super::room::{free_name, is_free, track_id_base, track_name};
use crate::arrange::unique_id;

/// The tracks as the ops of an edit so far leave them.
#[derive(Clone, Debug)]
pub(super) struct Lanes(Vec<Arc<Track>>);

impl Lanes {
    pub fn new(tracks: &[Arc<Track>]) -> Self {
        Self(tracks.to_vec())
    }

    pub fn find(&self, id: &str) -> Option<&Arc<Track>> {
        self.0.iter().find(|track| track.id == id)
    }

    pub fn is_free(&self, track: &str, start: Frame, duration: Frame) -> bool {
        let track = self.find(track);
        track.is_some_and(|track| is_free(track, start, duration))
    }

    fn main_index(&self) -> Option<usize> {
        self.0.iter().position(|track| track.is_main())
    }

    /// The main track, when a picture can start it.
    pub fn empty_main(&self) -> Option<&Arc<Track>> {
        let main = &self.0[self.main_index()?];
        (main.locked != Some(true) && main.items.is_empty()).then_some(main)
    }

    /// A track where a sound or a picture has room: for a sound the first one that is heard, for a
    /// picture the nearest one above the main track.
    pub fn free(&self, kind: TrackKind, start: Frame, duration: Frame) -> Option<&Arc<Track>> {
        if kind == TrackKind::Audio {
            return free_audio_track(&self.0, start, duration, |_| true);
        }
        let above = &self.0[..self.main_index().unwrap_or(0)];
        above.iter().rev().find(|track| {
            track.kind == TrackKind::Video
                && track.locked != Some(true)
                && is_free(track, start, duration)
        })
    }

    /// The next track with room when this one has none: for a sound one below it, else any that is
    /// heard, for a picture the nearest one above it.
    pub fn next_free(&self, from: &str, start: Frame, duration: Frame) -> Option<&Arc<Track>> {
        let index = self.index_of(from)?;
        let kind = self.0[index].kind;
        if kind == TrackKind::Audio {
            let is_below = |track: &Track| self.index_of(&track.id) > Some(index);
            return free_audio_track(&self.0, start, duration, is_below)
                .or_else(|| self.free(kind, start, duration));
        }
        let mut above = self.0[..index].iter().rev();
        above.find(|track| {
            track.kind == kind && track.locked != Some(true) && is_free(track, start, duration)
        })
    }

    /// This track when it has room, else the next one with some, else a new one beside it.
    pub fn room_beside(
        &mut self,
        track: &str,
        (start, duration): (Frame, Frame),
        taken: &mut HashSet<Id>,
        ops: &mut Vec<Op>,
    ) -> Id {
        if self.is_free(track, start, duration) {
            return track.to_owned();
        }
        if let Some(next) = self.next_free(track, start, duration) {
            return next.id.clone();
        }
        let (op, id) = self.add_beside(track, taken);
        ops.push(op);
        id
    }

    fn index_of(&self, id: &str) -> Option<usize> {
        self.0.iter().position(|track| track.id == id)
    }

    /// Adds a track for what has no room on this one: a sound one at the bottom, a picture one
    /// right over it.
    pub fn add_beside(&mut self, track: &str, taken: &mut HashSet<Id>) -> (Op, Id) {
        let index = self.index_of(track).unwrap_or(0);
        let kind = self.0.get(index).map_or(TrackKind::Audio, |it| it.kind);
        match kind {
            TrackKind::Audio => self.add(kind, taken),
            _ => self.add_at(index, kind, taken),
        }
    }

    /// Adds a track, a sound one at the bottom and a picture one right above the main track.
    pub fn add(&mut self, kind: TrackKind, taken: &mut HashSet<Id>) -> (Op, Id) {
        let index = match kind {
            TrackKind::Audio => self.0.len(),
            TrackKind::Video | TrackKind::Text => self.main_index().unwrap_or(0),
        };
        self.add_at(index, kind, taken)
    }

    fn add_at(&mut self, index: usize, kind: TrackKind, taken: &mut HashSet<Id>) -> (Op, Id) {
        let names = self.0.iter().map(|track| track.name.as_str());
        let new = NewTrack {
            name: free_name(names, track_name(kind)),
            id: unique_id(track_id_base(kind), taken),
            kind,
        };
        let op = new.at(index);
        let track = Track::new(new.id.clone(), kind, new.name, Vec::new());
        self.0.insert(index, Arc::new(track));
        (op, new.id)
    }

    /// Puts an item on a track, last or at a place among the clips of the main one.
    pub fn put(&mut self, track: &str, index: Option<usize>, item: Item) {
        self.change(track, |items| {
            let index = index.unwrap_or(items.len());
            items.insert(index, Arc::new(item));
        });
    }

    pub fn take_out(&mut self, gone: &HashSet<&str>) {
        for track in &mut self.0 {
            if track
                .items
                .iter()
                .any(|item| gone.contains(item.id.as_str()))
            {
                let items = &mut Arc::make_mut(track).items;
                items.retain(|item| !gone.contains(item.id.as_str()));
            }
        }
    }

    fn change(&mut self, track: &str, change: impl FnOnce(&mut Vec<Arc<Item>>)) {
        let track = self.0.iter_mut().find(|other| other.id == track);
        if let Some(track) = track {
            change(&mut Arc::make_mut(track).items);
        }
    }
}

/// The first unlocked audio track with room that `accepts` takes. Never one that is silent now, as
/// the new sound would be.
pub(super) fn free_audio_track(
    tracks: &[Arc<Track>],
    start: Frame,
    duration: Frame,
    accepts: impl Fn(&Track) -> bool,
) -> Option<&Arc<Track>> {
    let is_solo = |track: &Track| {
        track
            .mixer
            .as_ref()
            .is_some_and(|mixer| mixer.solo == Some(true))
    };
    let is_muted = |track: &Track| {
        track
            .mixer
            .as_ref()
            .is_some_and(|mixer| mixer.mute == Some(true))
    };
    let has_solo = tracks.iter().any(|track| is_solo(track));
    tracks.iter().find(|track| {
        track.kind == TrackKind::Audio
            && !track.is_main()
            && track.locked != Some(true)
            && !is_muted(track)
            && (!has_solo || is_solo(track))
            && is_free(track, start, duration)
            && accepts(track)
    })
}
