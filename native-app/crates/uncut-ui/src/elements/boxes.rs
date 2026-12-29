//! Where the elements of a graphic are in the picture, for one graphic at one frame.

use std::sync::Arc;

use gpui::{AppContext as _, Context};
use uncut_engine::NodeBox;
use uncut_model::{Id, Project};

use super::Elements;
use crate::host::Measure;

struct Measured {
    item: Id,
    frame: f64,
    project: Arc<Project>,
    boxes: Vec<NodeBox>,
}

#[derive(Default)]
pub(super) struct Boxes {
    measured: Option<Measured>,
    measure: Option<Box<dyn Measure>>,
    is_measuring: bool,
}

impl Boxes {
    #[cfg(feature = "driver")]
    pub fn is_measuring(&self) -> bool {
        self.is_measuring
    }

    fn at(&self, item: &str, frame: f64) -> Option<&Measured> {
        let measured = self.measured.as_ref()?;
        (measured.item == item && measured.frame == frame).then_some(measured)
    }
}

impl Elements {
    /// The lowest first. Those of a project that has just changed stay until the new ones are known.
    pub fn boxes(&self, item: &str, frame: f64) -> &[NodeBox] {
        let measured = self.boxes.at(item, frame);
        measured.map_or(&[], |measured| &measured.boxes)
    }

    /// Looks where the elements are at a frame of the project, unless that is known.
    pub fn measure(&mut self, item: &Id, frame: f64, cx: &mut Context<Self>) {
        let Some(board) = self.session.read(cx).kept_board() else {
            return;
        };
        let Some(clip) = board.clip(item) else { return };
        let local = frame - clip.start;
        let is_there = (0.0..clip.item.duration).contains(&local);
        let known = self.boxes.at(item, frame);
        let is_known = known.is_some_and(|it| Arc::ptr_eq(&it.project, &board.project));
        if !is_there || is_known || self.boxes.is_measuring {
            return;
        }
        self.boxes.is_measuring = true;
        let (artwork, open) = (self.artwork.clone(), self.boxes.measure.take());
        let (project, shown) = (board.project.clone(), clip.item.clone());
        let item = item.clone();
        let measured = cx.background_spawn(async move {
            let mut measure = open.or_else(|| artwork.measure());
            let boxes = measure.as_mut();
            let boxes = boxes.map(|measure| measure.boxes(&project, &shown, local));
            let measured = Measured {
                item,
                frame,
                project,
                boxes: boxes.unwrap_or_default(),
            };
            (measure, measured)
        });
        cx.spawn(async move |this, cx| {
            let (measure, measured) = measured.await;
            this.update(cx, |this, cx| {
                this.boxes = Boxes {
                    measured: Some(measured),
                    measure,
                    is_measuring: false,
                };
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Moves the box of an element that was dragged, with those in it.
    pub fn shift_box(&mut self, key: &str, (across, down): (f64, f64), cx: &mut Context<Self>) {
        let Some(measured) = &mut self.boxes.measured else {
            return;
        };
        let mut outer = None;
        for one in &mut measured.boxes {
            outer = outer.filter(|depth| one.depth > *depth);
            if &*one.id == key {
                outer = outer.or(Some(one.depth));
            }
            if outer.is_some() {
                one.shift(across, down);
            }
        }
        cx.notify();
    }
}
