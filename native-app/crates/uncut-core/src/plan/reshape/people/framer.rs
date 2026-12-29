//! Frames the shots of a film, and cuts a clip in which several shots of its video follow each
//! other where the next one needs another part of the picture.

use std::collections::HashMap;
use std::sync::Arc;

use uncut_model::{Frame, Id, ItemType, Op, Project};

use super::crops::{Crop, Piece, crops_of};
use super::{Shot, shots};
use crate::arrange::taken_ids;
use crate::clip_box::Size;
use crate::people::SeenInMedia;
use crate::plan::Desk;
use crate::plan::reshape::memory::{Origin, reframed};
use crate::plan::shot_changes::{Pieces, cut_into};

pub(super) struct Framer<'a> {
    pub before: Size,
    pub seen: &'a SeenInMedia,
}

/// What frames the shots of a timeline.
#[derive(Default)]
pub(super) struct Framed {
    pub ops: Vec<Op>,
    /// How many shots get another crop.
    pub count: usize,
    /// False when the shots can't be cut together.
    pub is_whole: bool,
}

/// A clip that nobody framed by hand.
struct Whole {
    id: Id,
    size: Size,
    /// Where another shot of its video starts.
    changes: Vec<Frame>,
}

/// A part of a clip in one crop. None is the middle.
struct View {
    from: Frame,
    crop: Option<Crop>,
}

/// The clips of a timeline in pieces, and what the pieces would be had the film kept its shape.
struct Cut {
    ops: Vec<Op>,
    ids: Vec<Vec<Id>>,
    desk: Desk,
    origins: HashMap<Id, Origin>,
}

impl Framer<'_> {
    /// The shots of a timeline, or only one of them.
    pub fn framed(&self, desk: &Desk, only: Option<&str>) -> Framed {
        let mut shots = shots(desk, self.before);
        shots.retain(|shot| only.is_none_or(|only| shot.spot.item.id == only));
        self.framed_together(desk, &shots).unwrap_or_default()
    }

    /// Every shot by itself first, to find its crop. Then only the cuts between two crops stay.
    fn framed_together(&self, desk: &Desk, shots: &[Shot]) -> Option<Framed> {
        let wholes: Vec<Whole> = shots.iter().map(|shot| self.whole(desk, shot)).collect();
        let made = made_project(desk, shots);
        let changes = wholes.iter().map(|whole| whole.changes.clone()).collect();
        let all = Cut::new(desk, &made, &wholes, changes)?;
        let mut crops = self.crops_in(&all);
        let views = wholes.iter().zip(&all.ids);
        let views: Vec<Vec<View>> = views
            .map(|(whole, ids)| views_of(whole, ids, &mut crops))
            .collect();

        let cuts = views.iter().map(|views| {
            let later = views.iter().skip(1);
            later.map(|view| view.from).collect()
        });
        let cut = Cut::new(desk, &made, &wholes, cuts.collect())?;
        let mut framed = Framed {
            ops: cut.ops.clone(),
            count: 0,
            is_whole: true,
        };
        for (ids, views) in cut.ids.iter().zip(views) {
            let is_whole = ids.len() == 1;
            for (id, view) in ids.iter().zip(views) {
                if view.crop.is_some() || !is_whole {
                    let op = cut.op_of(id, view.crop.as_ref());
                    framed.count += usize::from(op.is_some() && view.crop.is_some());
                    framed.ops.extend(op);
                }
            }
        }
        Some(framed)
    }

    fn whole(&self, desk: &Desk, shot: &Shot) -> Whole {
        let id = shot.spot.item.id.clone();
        let is_cut_along = desk
            .mates(&id)
            .any(|mate| mate.item.item_type == ItemType::Clip);
        let watched = self.seen.get(&shot.media).filter(|_| !is_cut_along);
        let changes = watched.map(|watched| desk.shot_changes(&shot.spot, &watched.starts));
        Whole {
            id,
            size: shot.origin.size,
            changes: changes.and_then(Result::ok).unwrap_or_default(),
        }
    }

    /// The crop of each piece that somebody is in.
    fn crops_in(&self, cut: &Cut) -> HashMap<Id, Crop> {
        let mut shots: Vec<Shot> = cut
            .ids
            .iter()
            .flatten()
            .filter_map(|id| cut.shot(id))
            .collect();
        shots.sort_by(|one, other| one.spot.start.total_cmp(&other.spot.start));
        let mut crops = HashMap::new();
        while let Some(first) = shots.first() {
            let media = first.media.clone();
            let (own, others): (Vec<_>, Vec<_>) =
                shots.into_iter().partition(|shot| shot.media == media);
            shots = others;
            let Some(watched) = self.seen.get(&media) else {
                continue;
            };
            let before = std::iter::once(None).chain(own.iter().map(Some));
            let pieces = own.iter().zip(before);
            let pieces: Vec<Piece> = pieces
                .map(|(shot, before)| shot.piece(cut.desk.project(), watched, before))
                .collect();
            let found = own.iter().zip(crops_of(&pieces));
            crops.extend(found.filter_map(|(shot, crop)| Some((shot.spot.item.id.clone(), crop?))));
        }
        crops
    }
}

/// The pieces of a clip, with those together that follow each other in the same crop.
fn views_of(whole: &Whole, ids: &[Id], crops: &mut HashMap<Id, Crop>) -> Vec<View> {
    let starts = std::iter::once(0.0).chain(whole.changes.iter().copied());
    let mut views: Vec<View> = Vec::new();
    for (from, id) in starts.zip(ids) {
        let crop = crops.remove(id);
        let is_same = |last: &View| match (&last.crop, &crop) {
            (None, None) => true,
            (Some(last), Some(crop)) => last.is_same(crop),
            _ => false,
        };
        if !views.last().is_some_and(is_same) {
            views.push(View { from, crop });
        }
    }
    views
}

/// The timeline with its shots as they were made.
fn made_project(desk: &Desk, shots: &[Shot]) -> Arc<Project> {
    let mut project = Project::clone(desk.project());
    for shot in shots {
        let track = Arc::make_mut(&mut project.tracks[shot.spot.lane]);
        track.items[shot.spot.index] = Arc::new(shot.origin.item.clone());
    }
    Arc::new(project)
}

impl Cut {
    fn new(
        desk: &Desk,
        made: &Arc<Project>,
        wholes: &[Whole],
        cuts: Vec<Vec<Frame>>,
    ) -> Option<Self> {
        let mut taken = taken_ids(desk.project());
        let (mut ops, mut ids) = (Vec::new(), Vec::with_capacity(wholes.len()));
        for (whole, cuts) in wholes.iter().zip(&cuts) {
            let pieces: Pieces = cut_into(&whole.id, cuts, &mut taken);
            ops.extend(pieces.ops);
            ids.push(pieces.ids);
        }
        let made = Desk::new(Desk::new(Arc::clone(made)).draft(&ops).ok()?);
        let origins = wholes.iter().zip(&ids).flat_map(|(whole, ids)| {
            let of = |id: &Id| {
                let item = made.find(id)?.item;
                let origin = Origin {
                    item: (**item).clone(),
                    size: whole.size,
                };
                Some((id.clone(), origin))
            };
            ids.iter().filter_map(of).collect::<Vec<_>>()
        });
        Some(Self {
            origins: origins.collect(),
            desk: Desk::new(desk.draft(&ops).ok()?),
            ids,
            ops,
        })
    }

    fn op_of(&self, id: &str, crop: Option<&Crop>) -> Option<Op> {
        let shot = self.shot(id)?;
        let project = self.desk.project();
        let set = crop.map(|crop| shot.framed(project, crop));
        reframed(
            shot.spot.item,
            set.unwrap_or_default(),
            &shot.origin,
            &project.canvas,
        )
    }

    fn shot(&self, id: &str) -> Option<Shot<'_>> {
        let origin = self.origins.get(id)?;
        let origin = Origin {
            item: origin.item.clone(),
            size: origin.size,
        };
        Shot::of(self.desk.project(), self.desk.find(id)?, origin)
    }
}
