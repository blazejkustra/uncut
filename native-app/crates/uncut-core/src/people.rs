//! Who is in a part of a video, made of what was seen at its moments. Boxes are 0 to 1 of the
//! picture, and moments count in the media's own seconds.

use std::collections::HashMap;

use uncut_model::Id;

use crate::clip_box::Rect;
use crate::plan::ShotStarts;
use crate::vision::Sight;

/// What there is to know of the videos of a film.
pub type SeenInMedia = HashMap<Id, Watched>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Watched {
    /// What was seen, in the order of its moments.
    pub sights: Vec<Sight>,
    pub starts: ShotStarts,
}

/// A person doesn't come further than this between two moments, as a share of the picture.
const STEP: f64 = 0.15;
/// Whoever was lost this long can come back in another place.
const LOST_SECONDS: f64 = 1.0;
/// Heads of the same person differ less than this in size.
const ALIKE: f64 = 0.5;
/// Heads smaller than this share of the picture's height belong to nobody a film is about, unless
/// there is nobody nearer. Then only the smallest don't count.
const SMALL_HEAD: f64 = 0.035;
const SMALLEST_HEAD: f64 = 0.02;
/// The head of somebody whose face isn't seen, as shares of their box.
const HEAD_WIDTH: f64 = 0.35;
const HEAD_HEIGHT: f64 = 0.3;

/// One person and where their head is.
#[derive(Clone, Debug, PartialEq)]
pub struct Person {
    /// By the second at which it was seen, rising.
    pub heads: Vec<(f64, Rect)>,
}

impl Person {
    fn last(&self) -> (f64, Rect) {
        self.heads[self.heads.len() - 1]
    }

    /// The head at any second, between the moments at which it was seen.
    pub fn head_at(&self, seconds: f64) -> Rect {
        let after = self.heads.partition_point(|(at, _)| *at <= seconds);
        let (from, to) = match (after.checked_sub(1), self.heads.get(after)) {
            (Some(before), Some(after)) => (self.heads[before], *after),
            (None, _) => return self.heads[0].1,
            (Some(before), None) => return self.heads[before].1,
        };
        let share = (seconds - from.0) / (to.0 - from.0).max(1e-6);
        let mix = |from: f64, to: f64| from + (to - from) * share;
        Rect {
            x: mix(from.1.x, to.1.x),
            y: mix(from.1.y, to.1.y),
            w: mix(from.1.w, to.1.w),
            h: mix(from.1.h, to.1.h),
        }
    }
}

/// The people of these moments, in the order in which they come. Those far away only when there is
/// nobody else.
pub fn people_in(sights: &[&Sight]) -> Vec<Person> {
    let near = people_of(sights, SMALL_HEAD);
    match near.is_empty() {
        true => people_of(sights, SMALLEST_HEAD),
        false => near,
    }
}

fn people_of(sights: &[&Sight], smallest: f64) -> Vec<Person> {
    let mut people: Vec<Person> = Vec::new();
    for sight in sights {
        let seconds = sight.seconds;
        for head in strangers(&mut people, heads_in(sight, smallest), seconds) {
            let is_back = |person: &&mut Person| {
                let (last, before) = person.last();
                let alike = before.h.min(head.h) / before.h.max(head.h);
                seconds - last > LOST_SECONDS && alike > ALIKE
            };
            match people.iter_mut().find(is_back) {
                Some(person) => person.heads.push((seconds, head)),
                None => people.push(Person {
                    heads: vec![(seconds, head)],
                }),
            }
        }
    }
    people
}

/// Gives each person the head nearest to where they were, and returns the heads that are left.
fn strangers(people: &mut [Person], heads: Vec<Rect>, seconds: f64) -> Vec<Rect> {
    let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
    for (who, person) in people.iter().enumerate() {
        let (_, last) = person.last();
        let near = heads.iter().enumerate();
        let near = near.map(|(which, head)| (distance(&last, head), who, which));
        pairs.extend(near.filter(|(away, ..)| *away <= STEP));
    }
    pairs.sort_by(|one, other| one.0.total_cmp(&other.0));
    let (mut found, mut taken) = (vec![false; people.len()], vec![false; heads.len()]);
    for (_, who, which) in pairs {
        if !found[who] && !taken[which] {
            (found[who], taken[which]) = (true, true);
            people[who].heads.push((seconds, heads[which]));
        }
    }
    let left = heads.into_iter().zip(taken).filter(|(_, taken)| !taken);
    left.map(|(head, _)| head).collect()
}

fn heads_in(sight: &Sight, smallest: f64) -> Vec<Rect> {
    let has_face = |body: &Rect| {
        let mut faces = sight.faces.iter().map(Rect::middle);
        faces.any(|(x, y)| {
            (body.x..=body.x + body.w).contains(&x) && (body.y..=body.y + body.h).contains(&y)
        })
    };
    let turned_away = sight.people.iter().filter(|body| !has_face(body));
    let heads = sight.faces.iter().copied().chain(turned_away.map(head_of));
    heads.filter(|head| head.h >= smallest).collect()
}

fn head_of(body: &Rect) -> Rect {
    let w = body.w * HEAD_WIDTH;
    Rect {
        x: body.x + (body.w - w) / 2.0,
        y: body.y,
        w,
        h: body.h * HEAD_HEIGHT,
    }
}

fn distance(one: &Rect, other: &Rect) -> f64 {
    let (one, other) = (one.middle(), other.middle());
    f64::hypot(one.0 - other.0, one.1 - other.1)
}
