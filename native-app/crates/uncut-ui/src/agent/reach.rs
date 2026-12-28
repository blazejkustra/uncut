//! How far the edits of a turn reach in the film, from the project before and after it.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use uncut_core::Layout;
use uncut_model::{Item, Project, Track};

/// In frames of the film as it is after the turn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reach {
    Film,
    /// From one frame to another, or a moment when both are the same.
    Stretch(f64, f64),
    /// So many stretches apart from each other, and where the first one starts.
    Places(usize, f64),
}

impl Reach {
    pub fn start(self) -> f64 {
        match self {
            Self::Film => 0.0,
            Self::Stretch(from, _) | Self::Places(_, from) => from,
        }
    }
}

type Span = (f64, f64);

struct Placed<'a> {
    track: &'a Track,
    item: &'a Item,
    start: f64,
}

impl Placed<'_> {
    fn span(&self) -> Span {
        (self.start, self.start + self.item.duration)
    }
}

struct Film<'a> {
    project: &'a Project,
    placed: Vec<Placed<'a>>,
    end: f64,
}

impl<'a> Film<'a> {
    fn new(project: &'a Arc<Project>) -> Self {
        let layout = Layout::new(&project.tracks);
        let tracks = project.tracks.iter().enumerate();
        let placed = tracks.flat_map(|(at, track)| {
            let starts = layout.starts(at).to_vec();
            let items = track.items.iter().zip(starts);
            items.map(move |(item, start)| Placed { track, item, start })
        });
        Self {
            project,
            placed: placed.collect(),
            end: layout.duration,
        }
    }

    fn main(&self) -> impl DoubleEndedIterator<Item = &Placed<'a>> {
        self.placed.iter().filter(|it| it.track.is_main())
    }

    fn by_id(&self) -> HashMap<&'a str, &Placed<'a>> {
        let named = self.placed.iter().map(|it| (it.item.id.as_str(), it));
        named.collect()
    }

    /// The clip of the main track at a frame, and how far into it the frame is.
    fn under(&self, frame: f64) -> (Option<&'a str>, f64) {
        let clip = self.main().rev().find(|it| it.start <= frame);
        match clip {
            Some(clip) => (Some(&clip.item.id), frame - clip.start),
            None => (None, frame),
        }
    }

    /// The clips of the main track that are here and in the other film, each with the one before it.
    fn neighbours(&self, others: &HashMap<&str, &Placed>) -> HashMap<&'a str, Option<&'a str>> {
        let mut last = None;
        let both = self.main().map(|it| it.item.id.as_str());
        let both = both.filter(|id| others.contains_key(id));
        both.map(|id| (id, last.replace(id))).collect()
    }

    fn plays_the_same(&self, other: &Self, item: &Item) -> bool {
        let id = item.sequence.as_deref();
        id.is_none_or(|id| self.project.sequence(id) == other.project.sequence(id))
    }
}

/// Canvas, theme and what goes over the whole sound.
fn changes_all(before: &Project, after: &Project) -> bool {
    before.canvas != after.canvas
        || before.theme != after.theme
        || before.master != after.master
        || before.motion_blur != after.motion_blur
}

/// The same but for its place, which moves along with the clips before it.
fn is_same(before: &Placed, after: &Placed) -> bool {
    let (old, new) = (before.track, after.track);
    let is_heard_and_seen_the_same = old.mixer == new.mixer && old.hidden == new.hidden;
    let without_start = |item: &Item| Item {
        start: None,
        ..item.clone()
    };
    old.id == new.id
        && is_heard_and_seen_the_same
        && (before.item == after.item || without_start(before.item) == without_start(after.item))
}

/// Where a clip was that isn't there any more, in the film as it is now.
fn place_of_removed(gone: &Placed, before: &Film, after: &Film) -> f64 {
    let here = after.by_id();
    let (clip, inside) = before.under(gone.start);
    if let Some(clip) = clip.and_then(|id| here.get(id)) {
        return clip.start + inside;
    }
    let mut later = before.main().filter(|it| it.start >= gone.start);
    let next = later.find_map(|it| here.get(it.item.id.as_str()));
    next.map_or(gone.start.min(after.end), |it| it.start)
}

/// Those that touch, or have less than a second between them, become one.
fn joined(mut spans: Vec<Span>, second: f64) -> Vec<Span> {
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut joined: Vec<Span> = Vec::new();
    for (from, to) in spans {
        match joined.last_mut() {
            Some(last) if from - last.1 < second => last.1 = last.1.max(to),
            _ => joined.push((from, to)),
        }
    }
    joined
}

/// None when nothing in the film changed.
pub fn reach(before: &Arc<Project>, after: &Arc<Project>) -> Option<Reach> {
    if changes_all(before, after) {
        return Some(Reach::Film);
    }
    let second = after.canvas.fps;
    let (old, new) = (Film::new(before), Film::new(after));
    let (was, is) = (old.by_id(), new.by_id());
    let (old_order, new_order) = (old.neighbours(&is), new.neighbours(&was));
    let stayed = |it: &Placed| {
        let id = it.item.id.as_str();
        let Some(before) = was.get(id).filter(|before| is_same(before, it)) else {
            return false;
        };
        let is_in_place = match it.track.is_main() {
            true => old_order.get(id) == new_order.get(id),
            false => before.start == it.start || old.under(before.start) == new.under(it.start),
        };
        is_in_place && old.plays_the_same(&new, it.item)
    };
    let changed: Vec<_> = new.placed.iter().filter(|it| !stayed(it)).collect();
    let of_main = changed.iter().filter(|it| it.track.is_main());
    let of_main = joined(of_main.map(|it| it.span()).collect(), second);
    let main: HashSet<_> = new.main().map(|it| it.item.id.as_str()).collect();
    let main_end = new.main().map(|it| it.span().1).fold(0.0, f64::max);
    let reaches_all = |&(from, to): &Span| from < second && to > main_end - second;
    if !main.is_empty() && of_main.first().is_some_and(reaches_all) {
        return Some(Reach::Film);
    }
    let gone = old.placed.iter();
    let gone = gone.filter(|it| !is.contains_key(it.item.id.as_str()));
    let gone = gone.map(|it| place_of_removed(it, &old, &new));
    let spans = changed.iter().map(|it| it.span());
    let spans = joined(spans.chain(gone.map(|at| (at, at))).collect(), second);
    match spans.as_slice() {
        [] => None,
        [(from, to)] => Some(Reach::Stretch(*from, *to)),
        [(from, _), ..] => Some(Reach::Places(spans.len(), *from)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use uncut_model::JsonField as _;

    fn clip(id: &str, frames: u32) -> Value {
        json!({ "id": id, "type": "clip", "media": "m", "in": 0, "duration": frames })
    }

    fn film(width: u32, main: &[Value], titles: &[(&str, u32, &str)]) -> Arc<Project> {
        let titles = titles.iter().map(|(id, start, text)| {
            json!({ "id": id, "type": "text", "start": start, "duration": 60, "text": text })
        });
        let project = json!({
            "format": "uncut.project/0", "name": "Film",
            "canvas": { "width": width, "height": 1080, "fps": 30, "background": "#000000" },
            "media": [],
            "tracks": [
                { "id": "t", "kind": "text", "name": "Text", "items": titles.collect::<Vec<_>>() },
                { "id": "v", "kind": "video", "name": "Main", "role": "main", "items": main },
            ],
        });
        Arc::new(Project::from_value(project).unwrap())
    }

    #[test]
    fn a_turn_reaches_the_film_a_stretch_or_some_places() {
        let shots = || {
            [
                clip("a", 150),
                clip("b", 150),
                clip("c", 150),
                clip("d", 150),
            ]
        };
        let title = ("t1", 480, "Bye");
        let before = film(1920, &shots(), &[title]);
        let from = |after: &Arc<Project>| reach(&before, after);
        assert_eq!(from(&before), None);
        assert_eq!(from(&film(1080, &shots(), &[title])), Some(Reach::Film));
        let new = ["e", "f", "g"].map(|id| clip(id, 200));
        assert_eq!(from(&film(1920, &new, &[])), Some(Reach::Film));

        let titled = film(1920, &shots(), &[("t0", 60, "Hi"), title]);
        assert_eq!(from(&titled), Some(Reach::Stretch(60.0, 120.0)));
        let titles = [("t0", 60, "Hi"), ("t1", 480, "The end")];
        let titled = film(1920, &shots(), &titles);
        assert_eq!(from(&titled), Some(Reach::Places(2, 60.0)));

        let [a, _, c, d] = shots();
        let shorter = film(1920, &[a, clip("b", 90), c, d], &[("t1", 420, "Bye")]);
        assert_eq!(from(&shorter), Some(Reach::Stretch(150.0, 240.0)));
        let [a, _, c, d] = shots();
        let without = film(1920, &[a, c, d], &[("t1", 330, "Bye")]);
        assert_eq!(from(&without), Some(Reach::Stretch(150.0, 150.0)));
    }
}
