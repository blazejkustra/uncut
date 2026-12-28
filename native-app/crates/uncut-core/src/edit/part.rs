use uncut_model::{Frame, Item, Project};

use super::cut::Cutter;
use super::draft::Part;

/// The frames [from, to) of an item under the same id, as two cuts leave them.
pub(crate) fn part_of(project: &Project, item: &Item, from: Frame, to: Frame) -> Option<Item> {
    let media = project
        .media
        .iter()
        .filter(|it| Some(&it.id) == item.media.as_ref());
    let media: Vec<_> = media.cloned().map(Part::Read).collect();
    let cutter = Cutter {
        media: &media,
        fps: project.canvas.fps,
    };
    let mut part = item.clone();
    if to < item.duration {
        cutter.split(&mut part, to, &item.id).ok()?;
    }
    if from > 0.0 {
        part = cutter.split(&mut part, from, &item.id).ok()?;
    }
    Some(part)
}
