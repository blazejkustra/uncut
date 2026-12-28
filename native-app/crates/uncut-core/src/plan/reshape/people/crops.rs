//! Which part of each shot shows in a new shape. The window rests wherever one place holds whoever
//! counts, and pieces of one take rest in the same place for as long as it holds all of them.

use crate::clip_box::Rect;
use crate::people::{Person, people_in};
use crate::plan::reframe::Pan;
use crate::vision::Sight;

/// The share of the window that heads have to stay in.
const INNER: f64 = 0.94;
/// The room beside a head, as a share of it.
const BESIDE_HEAD: f64 = 0.25;
/// Below a head, for the shoulders.
const BELOW_HEAD: f64 = 1.5;
/// A head doesn't ask for more than this share of the window to each side of its middle.
const LARGEST_HALF: f64 = 0.3;
/// Moments that may be off: somebody bends down, or Vision takes something else for a head.
const ODD: f64 = 0.03;
/// Whoever is seen in less than this share of a shot only passes.
const LEAST_SEEN: f64 = 0.15;
/// How much a person has to be there next to the one who is there most, to be kept in the picture
/// too, and to be followed in their place when the window already rests on them.
const COUNTS: f64 = 0.35;
const AS_MUCH: f64 = 0.6;

/// A shot of a video, or a piece of one.
pub(super) struct Piece<'a> {
    /// At its largest and at its smallest scale.
    pub near: Pan,
    pub far: Pan,
    pub sights: Vec<&'a Sight>,
    pub frames: f64,
    /// The window can move. It can't in a shot that zooms.
    pub can_move: bool,
    /// The piece before is right before it on its track, and of the same video.
    pub goes_on: bool,
}

/// The window's middle, as a share of the picture.
pub(super) enum Crop {
    Rests(f64),
    Follows(Person),
}

/// Where the window's middle may be.
#[derive(Clone, Copy)]
struct Room {
    least: f64,
    most: f64,
}

impl Room {
    fn shared(self, other: Self) -> Option<Self> {
        let room = Self {
            least: self.least.max(other.least),
            most: self.most.min(other.most),
        };
        (room.least <= room.most).then_some(room)
    }
}

enum Wish {
    Nobody,
    Rests { room: Room, middle: f64 },
    Follows(Person),
}

/// Pieces whose window rests in one place.
struct Rest {
    room: Room,
    /// Where each would have it, and how long it is.
    middles: Vec<(f64, f64)>,
}

/// The crops of the pieces of one video, in the order in which they play. None for those that
/// nobody is in.
pub(super) fn crops_of(pieces: &[Piece]) -> Vec<Option<Crop>> {
    let mut rests: Vec<Rest> = Vec::new();
    let mut chosen: Vec<Option<Result<usize, Person>>> = Vec::new();
    for piece in pieces {
        let held = rests.last().map(|rest| rest.room);
        chosen.push(match wish_of(piece, held) {
            Wish::Nobody => None,
            Wish::Follows(person) => Some(Err(person)),
            Wish::Rests { room, middle } => {
                let wanted = (middle, piece.frames);
                match rests
                    .last_mut()
                    .zip(held.and_then(|held| held.shared(room)))
                {
                    Some((rest, shared)) => {
                        rest.room = shared;
                        rest.middles.push(wanted);
                    }
                    None => rests.push(Rest {
                        room,
                        middles: vec![wanted],
                    }),
                }
                Some(Ok(rests.len() - 1))
            }
        });
    }
    let places: Vec<f64> = rests.into_iter().map(Rest::place).collect();
    let mut crops: Vec<Option<Crop>> = chosen
        .into_iter()
        .map(|chosen| match chosen? {
            Ok(rest) => Some(Crop::Rests(places[rest])),
            Err(person) => Some(Crop::Follows(person)),
        })
        .collect();
    hold_through(pieces, &mut crops);
    crops
}

/// A piece in which nobody is seen for a moment rests like the ones around it.
fn hold_through(pieces: &[Piece], crops: &mut [Option<Crop>]) {
    let resting = |crop: &Option<Crop>| match crop {
        Some(Crop::Rests(middle)) => Some(*middle),
        _ => None,
    };
    for at in 1..pieces.len() {
        if crops[at].is_none() && pieces[at].goes_on {
            crops[at] = resting(&crops[at - 1]).map(Crop::Rests);
        }
    }
    for at in (1..pieces.len()).rev() {
        if crops[at - 1].is_none() && pieces[at].goes_on {
            crops[at - 1] = resting(&crops[at]).map(Crop::Rests);
        }
    }
}

impl Rest {
    fn place(mut self) -> f64 {
        self.middles.sort_by(|one, other| one.0.total_cmp(&other.0));
        let half = self.middles.iter().map(|(_, frames)| frames).sum::<f64>() / 2.0;
        let mut frames = 0.0;
        let middle = self.middles.iter().find(|(_, length)| {
            frames += length;
            frames >= half
        });
        let middle = middle.map_or(0.5, |(middle, _)| *middle);
        middle.clamp(self.room.least, self.room.most)
    }
}

/// A person as they count for a piece.
struct Counted {
    person: Person,
    /// How large and how long they are seen.
    weight: f64,
    middle: f64,
    /// None when one window can't hold them.
    room: Option<Room>,
}

fn wish_of(piece: &Piece, held: Option<Room>) -> Wish {
    let mut people = counted(piece);
    if people.is_empty() {
        return Wish::Nobody;
    }
    let is_held = |one: &Counted| {
        let shared = held.zip(one.room);
        one.weight >= people[0].weight * AS_MUCH
            && shared.is_some_and(|(held, room)| held.shared(room).is_some())
    };
    let lead = people.iter().position(is_held).unwrap_or(0);
    let lead = people.remove(lead);
    let Some(mut room) = lead.room else {
        return moving(piece, lead);
    };
    let (mut least, mut most) = (lead.middle, lead.middle);
    for other in &people {
        let shared = other.room.and_then(|other| room.shared(other));
        if let Some(shared) = shared.filter(|_| other.weight >= lead.weight * COUNTS) {
            room = shared;
            (least, most) = (least.min(other.middle), most.max(other.middle));
        }
    }
    Wish::Rests {
        room,
        middle: f64::midpoint(least, most).clamp(room.least, room.most),
    }
}

fn moving(piece: &Piece, lead: Counted) -> Wish {
    if piece.can_move {
        return Wish::Follows(lead.person);
    }
    let middle = lead.middle.clamp(piece.far.least, piece.far.most);
    let room = Room {
        least: middle,
        most: middle,
    };
    Wish::Rests { room, middle }
}

/// Whoever counts in a piece, the one who is there most first.
fn counted(piece: &Piece) -> Vec<Counted> {
    let moments = piece.sights.len() as f64;
    let people = people_in(&piece.sights).into_iter();
    let people = people.filter(|person| person.heads.len() as f64 >= moments * LEAST_SEEN);
    let mut counted: Vec<Counted> = people
        .map(|person| {
            let heads = || person.heads.iter().map(|(_, head)| head);
            let size = part_of(heads().map(|head| head.h).collect(), 0.5);
            Counted {
                weight: size * person.heads.len() as f64 / moments,
                middle: part_of(
                    heads().map(|head| piece.near.middle_of(*head)).collect(),
                    0.5,
                ),
                room: room_for(piece, heads()),
                person,
            }
        })
        .collect();
    counted.sort_by(|one, other| other.weight.total_cmp(&one.weight));
    counted
}

/// Where the window holds all of these heads. None when they come too far.
fn room_for<'a>(piece: &Piece, heads: impl Iterator<Item = &'a Rect>) -> Option<Room> {
    let ends = heads.map(|head| ends_of(piece, head));
    let (starts, ends): (Vec<f64>, Vec<f64>) = ends.unzip();
    let half = piece.near.window * INNER / 2.0;
    let inside = |middle: f64| middle.clamp(piece.far.least, piece.far.most);
    let room = Room {
        least: inside(part_of(ends, 1.0 - ODD) - half),
        most: inside(part_of(starts, ODD) + half),
    };
    (room.least <= room.most).then_some(room)
}

/// What has to be seen of a person along the pan.
fn ends_of(piece: &Piece, head: &Rect) -> (f64, f64) {
    let pan = &piece.near;
    let (length, after) = match pan.is_across {
        true => (head.w, BESIDE_HEAD),
        false => (head.h, BELOW_HEAD),
    };
    let most = pan.window * LARGEST_HALF;
    let middle = pan.middle_of(*head);
    (
        middle - (length * (0.5 + BESIDE_HEAD)).min(most),
        middle + (length * (0.5 + after)).min(most),
    )
}

/// The value that this share of all of them is below.
fn part_of(mut values: Vec<f64>, share: f64) -> f64 {
    values.sort_by(f64::total_cmp);
    let last = values.len().saturating_sub(1) as f64;
    values
        .get((last * share).round() as usize)
        .copied()
        .unwrap_or(0.5)
}
