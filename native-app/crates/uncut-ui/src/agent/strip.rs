//! The film of a project in one thin line, for the card of a turn.

use std::sync::Arc;

use uncut_core::Timeline;
use uncut_model::{Item, Project};

/// The main track as blocks, in seconds.
#[derive(Clone, Debug, Default)]
pub struct Strip {
    pub length: f64,
    pub blocks: Vec<Block>,
}

#[derive(Clone, Copy, Debug)]
pub struct Block {
    pub start: f64,
    pub end: f64,
    pub is_changed: bool,
}

/// Blocks that weren't there before count as changed.
pub fn strip(project: &Arc<Project>, before: Option<&Arc<Project>>) -> Strip {
    let fps = project.canvas.fps;
    let timeline = Timeline::new(project);
    let Some(main) = project.tracks.iter().position(|track| track.is_main()) else {
        return Strip::default();
    };
    let old = before.and_then(|before| before.main_track());
    let is_same =
        |item: &Item| old.is_some_and(|track| track.items.iter().any(|it| it.as_ref() == item));
    let starts = timeline.layout().starts(main);
    let blocks = project.tracks[main].items.iter().zip(starts);
    let blocks = blocks.map(|(item, start)| Block {
        start: start / fps,
        end: (start + item.duration) / fps,
        is_changed: before.is_some() && !is_same(item),
    });
    let blocks: Vec<Block> = blocks.collect();
    Strip {
        length: blocks.last().map_or(0.0, |block| block.end),
        blocks,
    }
}
