use std::sync::Arc;

use serde_json::Value;
use uncut_compat::number;
use uncut_model::{Frame, Item, Object, Op};

use super::gaps::update_item;
use super::paced::ramp_cut;
use super::round::{
    Round, Taken, has_same_ramp, in_frame, is_reversed, shows_by_in_point, speed_of,
};

/// Where a piece of the leading item was before the edit, and how far it moved.
#[derive(Debug)]
pub struct Span {
    pub from: Frame,
    pub to: Frame,
    pub shift: Frame,
    pub piece: Arc<Item>,
    /// It plays another media, or in another way: its mates play on there without a link.
    pub is_foreign: bool,
    pub link: PieceLink,
}

/// The link of a piece and of what its mates have over it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PieceLink {
    Kept,
    Cleared,
    New(String),
}

impl PieceLink {
    /// The op that gives an item this link, when it has another one.
    pub fn op_for(&self, id: &str, item: &Item) -> Option<Op> {
        let link = match self {
            Self::Kept => return None,
            Self::Cleared => None,
            Self::New(link) => Some(link),
        };
        let has_old_link = item.linked_to.as_ref().is_some_and(|id| !id.is_empty());
        if link == item.link.as_ref() && !has_old_link {
            return None;
        }
        Some(update_item(id, link_set(link, item)))
    }
}

/// The fields that put an item into a link, or into none.
pub fn link_set(link: Option<&String>, item: &Item) -> Object {
    let mut set = Object::new();
    let link = link.map_or(Value::Null, |link| Value::from(link.as_str()));
    set.insert("link".to_owned(), link);
    if item.linked_to.as_ref().is_some_and(|id| !id.is_empty()) {
        set.insert("linkedTo".to_owned(), Value::Null);
    }
    set
}

/// The pieces of an item in the time before the edit.
pub fn spans_of(round: &Round, item: &Item, taken: &mut Taken) -> Vec<Span> {
    let pieces = round.pieces_of(item);
    let mut spans: Vec<_> = pieces
        .iter()
        .map(|piece| span_of(round, item, piece, pieces.len() == 1))
        .collect();
    let own = |span: &Span| !span.is_foreign;
    let kept = spans
        .iter()
        .position(|span| own(span) && span.piece.id == item.id)
        .or_else(|| spans.iter().position(own));
    for (index, span) in spans.iter_mut().enumerate() {
        span.link = if span.is_foreign {
            PieceLink::Cleared
        } else if Some(index) == kept {
            PieceLink::Kept
        } else {
            PieceLink::New(taken.new_link())
        };
    }
    spans.sort_by(|one, other| one.from.total_cmp(&other.from));
    if shows_by_in_point(round.before, item) {
        close_seams(&mut spans, speed_of(item));
    }
    spans
}

/// An in point is a whole frame of the media, which in slow motion lasts several of the timeline.
fn is_same_moment(one: Frame, other: Frame, speed: f64) -> bool {
    (one - other).abs() * speed < 1.0
}

/// Pieces less than a frame of the media apart were next to each other.
fn close_seams(spans: &mut [Span], speed: f64) {
    for index in 1..spans.len() {
        let seam = spans[index - 1].to;
        let span = &mut spans[index];
        if is_same_moment(span.from, seam, speed) && !span.is_foreign {
            span.shift += span.from - seam;
            span.to += seam - span.from;
            span.from = seam;
        }
    }
}

fn span_of(round: &Round, item: &Item, piece: &Arc<Item>, is_lone: bool) -> Span {
    let speed = speed_of(item);
    let before = round.start_before(item);
    let now = round.start_after(&piece.id).unwrap_or(0.0);
    let is_foreign = piece.media != item.media
        || speed_of(piece) != speed
        || is_reversed(piece) != is_reversed(item)
        || (!has_same_ramp(piece, item) && ramp_cut(item, piece).is_none());
    let from = if is_foreign {
        now
    } else if let Some(cut) = ramp_cut(item, piece) {
        before + cut
    } else if shows_by_in_point(round.before, item) {
        let cut = in_frame(piece) - in_frame(item);
        let near = before + number::round(cut / speed);
        let to_the_end = before + item.duration - piece.duration;
        if is_lone && cut != 0.0 && is_same_moment(near, to_the_end, speed) {
            to_the_end
        } else {
            near
        }
    } else if is_lone && piece.duration == item.duration {
        before
    } else {
        now
    };
    Span {
        from,
        to: from + piece.duration,
        shift: now - from,
        piece: Arc::clone(piece),
        is_foreign,
        link: PieceLink::Kept,
    }
}

/// A stretch of a linked item that goes with one piece, or that was cut out with the middle.
#[derive(Debug)]
pub struct Segment<'a> {
    pub from: Frame,
    pub to: Frame,
    pub span: Option<&'a Span>,
}

/// Cuts a stretch where the pieces begin and end.
pub fn segments_of(spans: &[Span], from: Frame, to: Frame) -> Vec<Segment<'_>> {
    let mut cuts: Vec<_> = spans
        .iter()
        .flat_map(|span| [span.from, span.to])
        .filter(|cut| *cut > from && *cut < to)
        .collect();
    cuts.sort_by(f64::total_cmp);
    cuts.dedup();
    let edges: Vec<_> = [from].into_iter().chain(cuts).chain([to]).collect();
    let mut segments: Vec<Segment> = Vec::new();
    for edge in edges.windows(2) {
        let span = span_for(spans, edge[0], edge[1]);
        match segments.last_mut() {
            Some(last) if is_same(last.span, span) => last.to = edge[1],
            _ => segments.push(Segment {
                from: edge[0],
                to: edge[1],
                span,
            }),
        }
    }
    segments
}

fn is_same(one: Option<&Span>, other: Option<&Span>) -> bool {
    match (one, other) {
        (Some(one), Some(other)) => std::ptr::eq(one, other),
        (None, None) => true,
        _ => false,
    }
}

fn span_for(spans: &[Span], from: Frame, to: Frame) -> Option<&Span> {
    let around = spans.iter().find(|span| span.from <= from && to <= span.to);
    let before_all = || spans.first().filter(|first| to <= first.from);
    let after_all = || spans.last().filter(|last| from >= last.to);
    around.or_else(before_all).or_else(after_all)
}
