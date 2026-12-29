//! Recordings of the same thing: lining them up by what they heard, and keeping the best sound.

mod pieces;
mod report;
mod shift;
mod use_sound;

use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;
use uncut_compat::number::round;
use uncut_model::{Frame, Id, Item, ItemType, MediaKind, Object};

use self::pieces::Host;
use self::report::{and_list, uneven_note, unsure_note};
pub use self::use_sound::SoundToUse;
use super::desk::{Desk, Spot};
use super::fields::Fields;
use super::labels::item_name;
use super::{Plan, Planned, Tracked};
use crate::arrange::{Retiming, retime_set, with_links};
use crate::same_sound::SameSound;
use crate::sound::sound_media;
use crate::source::Stock;

/// A clock that runs a little fast is made up for by less than this. Any other speed is on purpose.
const NEAR_NORMAL: f64 = 0.0025;

const TOO_FEW: &str = "Select two or more clips or sounds of the same thing first.";

/// How the times of recordings go together, by their media. One that isn't certain to have heard
/// the same as another isn't in it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SameSounds(HashMap<Id, (Id, SameSound)>);

impl SameSounds {
    /// `same`: how the times of a media go with those of another, the same one for all that heard
    /// the same.
    pub fn add(&mut self, media: Id, with: Id, same: SameSound) {
        self.0.insert(media, (with, same));
    }

    /// Where a second of the other one is in `one`.
    fn between(&self, one: &str, other: &str) -> Option<SameSound> {
        if one == other {
            return Some(SameSound::default());
        }
        let (first, one) = self.0.get(one)?;
        let (second, other) = self.0.get(other)?;
        (first == second).then(|| other.then(one.turned()))
    }
}

/// The items of one media that are linked, or one alone.
struct Recording<'a> {
    /// The one that is listened to.
    lead: Spot<'a>,
    members: Vec<Spot<'a>>,
    /// The media of what else is linked to them.
    linked_to: HashSet<&'a str>,
}

impl Recording<'_> {
    fn media(&self) -> &str {
        media_of(&self.lead)
    }

    fn is_on_main(&self) -> bool {
        self.members.iter().any(Spot::is_main)
    }

    fn is_picture(&self) -> bool {
        self.lead.item.item_type == ItemType::Clip
    }

    /// The one that stays has the lowest.
    fn rank(&self) -> (bool, i64) {
        (!self.is_on_main(), self.lead.start as i64)
    }
}

fn media_of<'a>(spot: &Spot<'a>) -> &'a str {
    spot.item.media.as_deref().unwrap_or_default()
}

/// What takes part when recordings are lined up.
struct Meeting<'a> {
    /// The clips that stay. Empty when only sounds are lined up.
    hosts: Vec<Host<'a>>,
    guests: Vec<Recording<'a>>,
    /// Those that nothing certain was found out about.
    unsure: Vec<String>,
    /// Those that can't play along.
    uneven: Vec<String>,
}

impl Desk {
    /// Whether these are two or more recordings, which might be of the same thing.
    pub fn can_line_up(&self, items: &[Id]) -> bool {
        self.recordings_of(items).is_ok()
    }

    /// The media to listen to.
    pub fn sounds_to_hear(&self, items: &[Id]) -> Result<Vec<Id>, String> {
        let mut media: Vec<Id> = Vec::new();
        for recording in self.recordings_of(&self.with_all_pieces(items))? {
            if !media.iter().any(|known| known == recording.media()) {
                media.push(recording.media().to_owned());
            }
        }
        Ok(media)
    }

    /// Puts recordings where the same sound is at the same time. The clips on the main track stay.
    /// What heard the same is cut along with them, and each part is linked to its piece.
    pub fn line_up(&self, items: &[Id], heard: &SameSounds) -> Planned<Tracked> {
        let items = &self.with_all_pieces(items);
        let meeting = self.meeting(items, heard)?;
        let mut done = if meeting.hosts.is_empty() {
            let (stays, others) = meeting.guests.split_first().ok_or(TOO_FEW)?;
            self.shift_to(stays, &others.iter().collect::<Vec<_>>(), heard)?
        } else {
            self.line_up_pieces(items, &meeting, heard)?
        };
        let more = [
            unsure_note(&meeting.unsure),
            uneven_note(&meeting.uneven),
            self.silent_note(items),
        ];
        let notes = done.note.into_iter().chain(more.into_iter().flatten());
        done.note = Some(notes.collect::<Vec<_>>().join(" "));
        Ok(done)
    }

    fn line_up_pieces(
        &self,
        items: &[Id],
        meeting: &Meeting,
        heard: &SameSounds,
    ) -> Planned<Tracked> {
        let on_main = meeting.guests.iter().filter(|it| it.is_on_main());
        let off_main = self.off_main(&on_main.collect::<Vec<_>>());
        let mut ops = with_links(self.project(), &off_main)?;
        let desk = Self::new(self.draft(&ops)?);
        let Meeting { hosts, guests, .. } = desk.meeting(items, heard)?;
        let between = |host: &str, guest: &str| heard.between(host, guest);
        let laid = desk.lay_along(&hosts, &guests.iter().collect::<Vec<_>>(), &between)?;
        ops.extend(laid.ops);
        self.draft(&ops)?;

        let names = |is_laid: bool| {
            let mut names = IndexMap::new();
            for it in &guests {
                if laid.media.contains(it.media()) == is_laid {
                    names
                        .entry(it.media())
                        .or_insert_with(|| desk.name(&it.lead));
                }
            }
            names.into_values().collect::<Vec<String>>()
        };
        let to = and_list(&hosts.iter().map(|it| it.name.clone()).collect::<Vec<_>>());
        let lined_up = names(true);
        let away = names(false);
        if lined_up.is_empty() {
            let name = away.first().ok_or(TOO_FEW)?;
            return Err(format!(
                "{name} heard nothing of what {to} shows, so nothing was moved."
            ));
        }
        let what = match &lined_up[..] {
            [one] => format!("{one} is"),
            many => format!("{} recordings are", many.len()),
        };
        let pieces = match hosts.iter().map(|host| host.picture.count()).sum::<usize>() {
            count if count == hosts.len() => String::new(),
            count => format!("the {count} pieces of "),
        };
        let already = if ops.is_empty() { " already" } else { "" };
        let mut notes = vec![format!("{what} lined up with {pieces}{to}{already}.")];
        if laid.is_shorter {
            let who = if lined_up.len() == 1 { "it" } else { "they" };
            notes.push(format!("What {who} recorded besides was cut off."));
        }
        notes.extend(laid.clocks);
        notes.extend(hosts.iter().filter_map(|host| desk.skipped_note(host)));
        notes.extend(
            away.iter()
                .map(|name| format!("{name} heard nothing of what {to} shows, so it stayed.")),
        );
        Ok(Tracked {
            plan: Plan::new(ops, format!("Line up with {to} by sound")),
            note: Some(notes.join(" ")),
        })
    }

    /// `sound`: the recording that is heard from then on.
    pub(super) fn line_up_and_use(
        &self,
        items: &[Id],
        heard: &SameSounds,
        sound: Option<&str>,
    ) -> Planned<Tracked> {
        let mut lined_up = self.line_up(items, heard)?;
        if let Some(sound) = sound {
            let after = Self::new(self.draft(&lined_up.plan.ops)?);
            let used = after.use_sound(items, sound, Some(heard))?;
            lined_up.plan.ops.extend(used.plan.ops);
            let notes = lined_up.note.into_iter().chain(used.note);
            lined_up.note = Some(notes.collect::<Vec<_>>().join(" "));
        }
        Ok(lined_up)
    }

    fn meeting(&self, items: &[Id], heard: &SameSounds) -> Result<Meeting<'_>, String> {
        let recordings = self.recordings_of(items)?;
        let media: HashSet<_> = recordings.iter().map(|it| media_of(&it.lead)).collect();
        let is_sure = |it: &Recording| {
            let mut others = media.iter().filter(|other| **other != it.media());
            others.any(|other| heard.between(other, it.media()).is_some())
        };
        let count = media.len();
        let (sure, unsure): (Vec<_>, Vec<_>) = recordings
            .into_iter()
            .partition(|it| count == 1 || is_sure(it));
        let names = |of: &[Recording]| {
            let of: IndexMap<_, _> = of
                .iter()
                .map(|it| (it.media(), self.name(&it.lead)))
                .collect();
            of.into_values().collect::<Vec<String>>()
        };
        let unsure = names(&unsure);
        if sure.is_empty() {
            return Err(match count {
                2 => "These two don't share a sound, so nothing was moved.".to_owned(),
                _ => "None of these share a sound, so nothing was moved.".to_owned(),
            });
        }

        let hosts = self.hosts(&sure, heard);
        let is_host = |it: &Recording| {
            hosts
                .iter()
                .any(|host| host.media == it.media() && (count > 1 || host.lane == it.lead.lane))
        };
        let guests = sure.into_iter().filter(|it| !is_host(it));
        let (guests, uneven): (Vec<_>, Vec<_>) = guests.partition(|it| is_plain(it.lead.item));
        let uneven = names(&uneven);
        if guests.len() < 2 && (hosts.is_empty() || guests.is_empty()) {
            return Err(uneven_note(&uneven).unwrap_or_else(|| TOO_FEW.to_owned()));
        }
        Ok(Meeting {
            hosts,
            guests,
            unsure,
            uneven,
        })
    }

    /// The clips that the others go along with: those on the main track that don't show the same
    /// moments as one before them. Without any there, the first clip.
    fn hosts<'a>(&'a self, recordings: &[Recording<'a>], heard: &SameSounds) -> Vec<Host<'a>> {
        let mut hosts: Vec<Host> = Vec::new();
        let mut on_main: IndexMap<&str, Vec<&Recording<'a>>> = IndexMap::new();
        for recording in recordings.iter().filter(|it| it.is_on_main()) {
            on_main
                .entry(media_of(&recording.lead))
                .or_default()
                .push(recording);
        }
        for (media, pieces) in on_main {
            let is_shown = |piece: &&Recording| {
                hosts.iter().any(|host| {
                    let same = heard.between(host.media, media);
                    same.is_some_and(|same| self.is_under(&host.picture, piece, same))
                })
            };
            if !pieces.iter().all(is_shown) {
                hosts.extend(self.host(&pieces[0].lead));
            }
        }
        if hosts.is_empty()
            && let Some(clip) = recordings.iter().find(|it| it.is_picture())
        {
            hosts.extend(self.host(&clip.lead));
        }
        hosts
    }

    /// Two or more recordings among these items, those on the main track first.
    fn recordings_of(&self, items: &[Id]) -> Result<Vec<Recording<'_>>, String> {
        let recordings = self.all_recordings(items);
        let is_other = |it: &Recording| {
            it.media() != recordings[0].media() || it.lead.lane != recordings[0].lead.lane
        };
        if recordings.iter().any(is_other) {
            return Ok(recordings);
        }
        Err(match &self.silent(items)[..] {
            [] => TOO_FEW.to_owned(),
            [name, ..] => format!("{name} has no sound to line it up by."),
        })
    }

    fn all_recordings(&self, items: &[Id]) -> Vec<Recording<'_>> {
        let mut seen = HashSet::new();
        let mut recordings: Vec<Recording> = Vec::new();
        for spot in self.find_all(items) {
            let members = std::iter::once(spot).chain(self.mates(&spot.item.id));
            let members = members.filter(|it| {
                matches!(it.item.item_type, ItemType::Clip | ItemType::Audio)
                    && seen.insert(it.item.id.clone())
            });
            let mut of_media: IndexMap<&str, Vec<Spot>> = IndexMap::new();
            for member in members {
                of_media.entry(media_of(&member)).or_default().push(member);
            }
            let media: HashSet<_> = of_media.keys().copied().collect();
            for (own, members) in of_media {
                let heard = members.iter().filter(|member| self.has_sound(member.item));
                let lead = heard
                    .min_by_key(|it| (!it.is_main(), it.item.item_type != ItemType::Clip))
                    .copied();
                recordings.extend(lead.map(|lead| Recording {
                    lead,
                    members,
                    linked_to: media.iter().copied().filter(|it| *it != own).collect(),
                }));
            }
        }
        recordings.sort_by_key(Recording::rank);
        recordings
    }

    /// The names of the videos among these items that have no sound.
    fn silent(&self, items: &[Id]) -> Vec<String> {
        let is_silent = |spot: &Spot| {
            spot.item.item_type == ItemType::Clip
                && self.has_time(spot.item)
                && !self.has_sound(spot.item)
        };
        let silent = self.find_all(items).into_iter().filter(is_silent);
        let names: IndexMap<_, _> = silent.map(|it| (media_of(&it), self.name(&it))).collect();
        names.into_values().collect()
    }

    /// These items with every piece of the clips among them, and with what else plays there of the
    /// other recordings.
    fn with_all_pieces(&self, items: &[Id]) -> Vec<Id> {
        let recordings = self.all_recordings(items);
        let has_main = recordings.iter().any(Recording::is_on_main);
        let clips = recordings.iter().filter(|it| it.is_picture());
        let clips = clips.filter(|it| it.is_on_main() == has_main);
        let clips = clips.take(if has_main { usize::MAX } else { 1 });
        let clips: Vec<_> = clips.map(|it| (it.media(), it.lead.lane)).collect();
        let is_piece = |spot: &Spot| {
            spot.item.item_type == ItemType::Clip && clips.contains(&(media_of(spot), spot.lane))
        };
        let pieces: Vec<_> = self.spots().filter(is_piece).collect();
        let others = recordings.iter().map(|it| it.media());
        let others: HashSet<_> = others
            .filter(|media| !clips.iter().any(|clip| clip.0 == *media))
            .collect();
        let plays_there = |spot: &Spot| {
            others.contains(media_of(spot))
                && !spot.is_main()
                && pieces
                    .iter()
                    .any(|piece| piece.start < spot.end() && spot.start < piece.end())
        };
        let mut all = items.to_vec();
        let mut known: HashSet<_> = items.iter().map(String::as_str).collect();
        for spot in pieces
            .iter()
            .copied()
            .chain(self.spots().filter(plays_there))
        {
            if known.insert(&spot.item.id) {
                all.push(spot.item.id.clone());
            }
        }
        all
    }

    fn name(&self, spot: &Spot) -> String {
        item_name(self.project(), spot.item)
    }

    /// Whether its media has a sound, whatever the item does with it.
    fn has_sound(&self, item: &Item) -> bool {
        let loud = Item {
            mute: None,
            ..item.clone()
        };
        sound_media(self.project(), &loud).is_some()
    }

    fn has_time(&self, item: &Item) -> bool {
        let media = self.media_of(item);
        media.is_some_and(|media| media.kind != MediaKind::Image)
    }

    /// The fields that play the same part of the media at another pace, and its length then. That
    /// of another clock changes the pitch by less than anybody hears, and keeping it would cost
    /// some of the sound. At another speed the pitch is as that of `stays`.
    fn at_pace(&self, item: &Item, faster: f64, wanted: Frame, stays: &Item) -> (Object, Frame) {
        const STEPS: f64 = 1e7;
        let old = speed_of(item);
        let new = round(old * faster * STEPS) / STEPS;
        let from = item.in_frame.unwrap_or(0.0);
        let (starts, duration) = Stock::of(self.project(), item).fit(from, new, wanted);
        let keeps_pitch = !near(new) && stays.keep_pitch != Some(false);
        let set = Fields::new()
            .number("speed", new)
            .when(!keeps_pitch, |fields| fields.flag("keepPitch", false))
            .when(keeps_pitch, |fields| fields.null("keepPitch"))
            .when(starts != from, |fields| fields.number("in", starts))
            .when(item.speed_span.is_some(), |fields| fields.null("speedSpan"));
        let to = Retiming {
            duration,
            ratio: old / new,
            fps: self.fps(),
        };
        (retime_set(item, set.into_object(), to), duration)
    }
}

/// It plays forwards at one speed.
fn is_plain(item: &Item) -> bool {
    item.speed_curve().is_none() && !item.is_reversed() && item.loops != Some(true)
}

fn near(speed: f64) -> bool {
    (speed - 1.0).abs() <= NEAR_NORMAL
}

fn speed_of(item: &Item) -> f64 {
    item.speed.unwrap_or(1.0)
}

#[cfg(test)]
mod pieces_tests;
#[cfg(test)]
mod tests;
