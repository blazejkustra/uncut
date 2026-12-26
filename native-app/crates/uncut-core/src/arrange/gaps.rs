use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use serde_json::Value;
use uncut_compat::json;
use uncut_compat::number::round;
use uncut_model::timeline::{gap_of, main_starts};
use uncut_model::{Frame, Id, Item, MoveItem, Object, Op, SetTransition, Track, UpdateItem};

/// Ops for the main track, and where each of its items starts after them.
#[derive(Clone, Debug, Default)]
pub struct Placement {
    pub ops: Vec<Op>,
    pub starts: HashMap<Id, Frame>,
}

/// The gaps that start each main item at `wanted`, or right after the one before it when that is
/// later. The items in `cleared` have lost their gap to an earlier op of the same edit.
pub fn gap_ops(
    order: &[Arc<Item>],
    wanted: impl Fn(&Item) -> Frame,
    cleared: &HashSet<Id>,
) -> Placement {
    let mut placement = Placement::default();
    let mut end = 0.0;
    for item in order {
        let start = f64::max(end, round(wanted(item)));
        let gap = start - end;
        let had = if cleared.contains(&item.id) {
            0.0
        } else {
            gap_of(item)
        };
        if gap != had {
            placement.ops.push(set_gap(&item.id, gap));
        }
        placement.starts.insert(item.id.clone(), start);
        end = start + item.duration;
    }
    placement
}

fn set_gap(item: &str, gap: Frame) -> Op {
    let gap = if gap > 0.0 {
        json::number(gap)
    } else {
        Value::Null
    };
    let mut set = Object::new();
    set.insert("gap".to_owned(), gap);
    update_item(item, set)
}

pub(crate) fn update_item(item: &str, set: Object) -> Op {
    UpdateItem::new(item.to_owned(), set).into()
}

pub(crate) fn clear_transition(item: &str) -> Op {
    SetTransition::new(item.to_owned(), Value::Null).into()
}

/// The gaps that keep the other main items where they are when those in `gone` are deleted.
pub(crate) fn keep_places(track: &Track, gone: &HashSet<&str>) -> Vec<Op> {
    let ids = track.items.iter().map(|item| item.id.as_str());
    let before: HashMap<_, _> = ids.zip(main_starts(&track.items)).collect();
    let kept = track.items.iter();
    let kept: Vec<_> = kept
        .filter(|item| !gone.contains(item.id.as_str()))
        .cloned()
        .collect();
    gap_ops(&kept, |item| before[item.id.as_str()], &HashSet::new()).ops
}

/// The gaps that remain when the main items in `gone` are deleted and the rest closes up: the space
/// before a deleted item goes to the next one that stays.
pub(crate) fn pass_on_gaps(track: &Track, gone: &HashSet<&str>) -> Vec<Op> {
    let mut ops = Vec::new();
    let mut carried = 0.0;
    for item in &track.items {
        if gone.contains(item.id.as_str()) {
            carried += gap_of(item);
            continue;
        }
        if carried > 0.0 {
            ops.push(set_gap(&item.id, gap_of(item) + carried));
        }
        carried = 0.0;
    }
    ops
}

/// Moves some main items together. They keep their order and the space between them, the others
/// stay where they are, and one that would land on another goes after it.
pub fn shift_main_items(track: &Track, moving: &HashSet<Id>, shift: Frame) -> Placement {
    let ids = track.items.iter().map(|item| item.id.as_str());
    let before: HashMap<_, _> = ids.zip(main_starts(&track.items)).collect();
    let wanted = |item: &Item| {
        let shift = if moving.contains(&item.id) {
            shift
        } else {
            0.0
        };
        before[item.id.as_str()] + shift
    };
    let order = order_after(track, moving, wanted);
    let moves = reorder(track, &order, moving);
    let cleared = moves.iter().map(|op| op.item.clone()).collect();
    let gaps = gap_ops(&order, wanted, &cleared);

    let mut ops = lost_transitions(track, &order, &gaps.starts);
    ops.extend(moves.into_iter().map(Op::from));
    ops.extend(gaps.ops);
    Placement {
        ops,
        starts: gaps.starts,
    }
}

/// By the middles of the items. Moving items next to each other are one block, so nothing lands
/// inside it.
fn order_after(
    track: &Track,
    moving: &HashSet<Id>,
    wanted: impl Fn(&Item) -> Frame,
) -> Vec<Arc<Item>> {
    let is_moving = |item: &Arc<Item>| moving.contains(&item.id);
    let blocks = track
        .items
        .chunk_by(|one, next| is_moving(one) && is_moving(next));
    let mut blocks: Vec<_> = blocks
        .map(|block| {
            let last = &block[block.len() - 1];
            let middle = (wanted(&block[0]) + wanted(last) + last.duration) / 2.0;
            (middle, block)
        })
        .collect();
    blocks.sort_by(|(one, _), (other, _)| one.total_cmp(other));
    let items = blocks.into_iter().flat_map(|(_, block)| block);
    items.cloned().collect()
}

/// Each moving item goes right after the one it now follows.
fn reorder(track: &Track, order: &[Arc<Item>], moving: &HashSet<Id>) -> Vec<MoveItem> {
    let mut now: Vec<_> = track.items.iter().map(|item| &item.id).collect();
    let mut moves = Vec::new();
    for (place, item) in order.iter().enumerate() {
        let Some(from) = now.iter().position(|id| **id == item.id) else {
            continue;
        };
        if !moving.contains(&item.id) {
            continue;
        }
        now.remove(from);
        let previous = place.checked_sub(1).map(|previous| &order[previous].id);
        let index = previous.map_or(0, |previous| {
            let place = now.iter().position(|id| *id == previous);
            place.map_or(0, |place| place + 1)
        });
        now.insert(index, &item.id);
        if index != from {
            moves.push(MoveItem {
                index: Some(index as f64),
                ..MoveItem::new(item.id.clone())
            });
        }
    }
    moves
}

/// A transition needs the clip it was made for, right before its own.
fn lost_transitions(track: &Track, order: &[Arc<Item>], starts: &HashMap<Id, Frame>) -> Vec<Op> {
    let pairs = track.items.windows(2);
    let previous: HashMap<_, _> = pairs.map(|pair| (&pair[1].id, &pair[0].id)).collect();
    let mut ops = Vec::new();
    let mut before: Option<&Arc<Item>> = None;
    for item in order {
        let end = before.map_or(0.0, |before| starts[&before.id] + before.duration);
        let follows_another = previous.get(&item.id).copied() != before.map(|before| &before.id);
        if item.transition_in.is_some() && (starts[&item.id] > end || follows_another) {
            ops.push(clear_transition(&item.id));
        }
        before = Some(item);
    }
    ops
}
