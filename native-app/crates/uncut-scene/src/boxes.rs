//! Where the named nodes of a drawing are, for whoever picks and moves them by hand.

use std::sync::Arc;

use kurbo::{Affine, Point, Rect, Vec2};

use crate::draw::{Command, Homography, bounds_of};
use crate::node::Node;
use crate::resolve::{Resolver, Scene, SceneError};

/// A named node, around everything it draws.
#[derive(Clone, Debug, PartialEq)]
pub struct NodeBox {
    pub id: Arc<str>,
    /// In canvas pixels.
    pub area: Rect,
    /// How many named nodes it lies in. Those in it come right after it.
    pub depth: usize,
    parent: Affine,
}

impl NodeBox {
    /// A way on the canvas as the node's own x and y count it.
    pub fn way(&self, across: f64, down: f64) -> [f64; 2] {
        let back = self.parent.inverse();
        let way = back * Point::new(across, down) - back * Point::ORIGIN;
        [way.x, way.y]
    }

    pub fn holds(&self, (x, y): (f64, f64), slack: f64) -> bool {
        self.area.inflate(slack, slack).contains(Point::new(x, y))
    }

    pub fn shift(&mut self, across: f64, down: f64) {
        self.area = self.area + Vec2::new(across, down);
    }
}

/// What is gathered while a drawing is laid out.
#[derive(Default)]
pub(crate) struct Boxes {
    found: Vec<NodeBox>,
    depth: usize,
}

impl Scene {
    /// Before a node is drawn. None when nobody asks for it.
    pub(crate) fn begin_box(&mut self, node: &Node, parent: Affine) -> Option<usize> {
        let boxes = self.boxes.as_mut()?;
        boxes.found.push(NodeBox {
            id: node.id.clone()?,
            area: Rect::ZERO,
            depth: boxes.depth,
            parent,
        });
        boxes.depth += 1;
        Some(boxes.found.len() - 1)
    }

    pub(crate) fn end_box(&mut self, begun: Option<usize>, drawn: &[Command]) {
        let Some((boxes, index)) = self.boxes.as_mut().zip(begun) else {
            return;
        };
        boxes.found[index].area = bounds_of(drawn).unwrap_or_default();
        boxes.depth -= 1;
    }

    pub(crate) fn boxes_so_far(&self) -> usize {
        self.boxes.as_ref().map_or(0, |boxes| boxes.found.len())
    }

    /// The nodes in one that leans back were laid out as if it stood flat.
    pub(crate) fn tilt_boxes(&mut self, from: usize, tilt: &Homography, place: Affine) {
        let Some(boxes) = &mut self.boxes else { return };
        for one in &mut boxes.found[from..] {
            one.area = tilt.bounds(one.area);
            one.parent = place * one.parent;
        }
    }
}

impl Resolver {
    /// The named nodes that draw something, in the order they are drawn.
    pub fn boxes(
        &mut self,
        nodes: &[Node],
        canvas: (u32, u32),
    ) -> Result<Vec<NodeBox>, SceneError> {
        let mut scene = Scene::of(canvas);
        scene.boxes = Some(Boxes::default());
        self.add_all(nodes, Affine::IDENTITY, &mut scene, &mut Vec::new())?;
        let found = scene.boxes.map_or(Vec::new(), |boxes| boxes.found);
        Ok(found
            .into_iter()
            .filter(|one| one.area.area() > 0.0)
            .collect())
    }
}
