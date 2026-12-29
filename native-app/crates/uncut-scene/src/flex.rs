//! Rows and columns, laid out by taffy as a browser lays out flex boxes.

use taffy::prelude::{
    AlignItems, AvailableSpace, Dimension, Display, FlexDirection, FlexWrap, JustifyContent,
    NodeId, Rect, Size, Style, TaffyTree, auto, length,
};

use crate::node::{Flex, Node, NodeContent, Place};
use crate::resolve::{Inner, Measured, Resolver, Scene, SceneError, Spot};
use crate::text::{TextAlign, TextNode, TextWidth};

/// So that a text still fits the width it was measured with, after rounding.
const LEEWAY: f64 = 0.01;

impl Resolver {
    pub(crate) fn measure_flex(
        &mut self,
        node: &Node,
        scene: &mut Scene,
    ) -> Result<Measured, SceneError> {
        let mut tree: TaffyTree<&Node> = TaffyTree::new();
        tree.disable_rounding();
        let root = plant(node, &mut tree).map_err(|error| scene.refuse(error.to_string()))?;
        let mut failure = None;
        let space = Size {
            width: AvailableSpace::MaxContent,
            height: AvailableSpace::MaxContent,
        };
        let laid = tree.compute_layout_with_measure(root, space, |inputs, _, leaf, style| {
            let Some(leaf) = leaf else {
                return taffy::compute_leaf_layout(inputs, style, |_, _| 0.0, |_, _| Size::ZERO);
            };
            let mut measure = |known: Size<Option<f32>>, available: Size<AvailableSpace>| {
                let most = known.width.or(match available.width {
                    AvailableSpace::Definite(width) => Some(width),
                    AvailableSpace::MinContent => Some(0.0),
                    AvailableSpace::MaxContent => None,
                });
                let size = self.size_within(leaf, most.map(f64::from), scene);
                let [width, height] = size.unwrap_or_else(|error| {
                    failure = Some(error);
                    [0.0; 2]
                });
                Size {
                    width: known.width.unwrap_or(width as f32),
                    height: known.height.unwrap_or(height as f32),
                }
            };
            taffy::compute_leaf_layout(inputs, style, |_, _| 0.0, &mut measure)
        });
        if let Some(error) = failure {
            return Err(error);
        }
        laid.map_err(|error| scene.refuse(error.to_string()))?;
        self.harvest(node, root, &tree, scene)
    }

    /// The size of something in a row or column that has this much room.
    fn size_within(
        &mut self,
        node: &Node,
        most: Option<f64>,
        scene: &mut Scene,
    ) -> Result<[f64; 2], SceneError> {
        match (&node.content, most) {
            (NodeContent::Text(text), Some(most)) => {
                Ok(self.text.lay_out(&narrowed(text, most)).size)
            }
            _ => Ok(self.measure(node, scene)?.size),
        }
    }

    fn harvest(
        &mut self,
        node: &Node,
        id: NodeId,
        tree: &TaffyTree<&Node>,
        scene: &Scene,
    ) -> Result<Measured, SceneError> {
        let refuse = |error: taffy::TaffyError| scene.refuse(error.to_string());
        let size = tree.layout(id).map_err(refuse)?.size;
        let size = [f64::from(size.width), f64::from(size.height)];
        let inner = match &node.content {
            NodeContent::Flex(flex) => {
                let mut spots = Vec::with_capacity(flex.children.len());
                let places = tree.children(id).map_err(refuse)?;
                for (child, id) in flex.children.iter().zip(places) {
                    let corner = tree.layout(id).map_err(refuse)?.location;
                    let measured = self.harvest(child, id, tree, scene)?;
                    let at = |start: f32, own: f64, side: usize| {
                        f64::from(start) + own + child.anchor[side] * measured.size[side]
                    };
                    spots.push(Spot {
                        at: [at(corner.x, child.x, 0), at(corner.y, child.y, 1)],
                        measured,
                    });
                }
                Inner::Flex(spots)
            }
            NodeContent::Text(text) => self.fitted(text, size[0]),
            _ => Inner::Own,
        };
        Ok(Measured { size, inner })
    }

    /// The text broken and aligned as in a box of this width.
    fn fitted(&mut self, text: &TextNode, width: f64) -> Inner {
        let own = self.text.lay_out(text).size[0];
        if own > width + LEEWAY {
            return Inner::Text(Box::new(narrowed(text, width)));
        }
        if own < width - LEEWAY && text.style.align != TextAlign::Left {
            return Inner::Text(Box::new(with_width(text, TextWidth::Fixed(width))));
        }
        Inner::Own
    }
}

fn narrowed(text: &TextNode, most: f64) -> TextNode {
    match text.style.width {
        TextWidth::UpTo(own) => with_width(text, TextWidth::UpTo(own.min(most + LEEWAY))),
        TextWidth::Fixed(_) | TextWidth::Unbroken => text.clone(),
    }
}

fn with_width(text: &TextNode, width: TextWidth) -> TextNode {
    let mut text = text.clone();
    text.style.width = width;
    text
}

fn plant<'n>(node: &'n Node, tree: &mut TaffyTree<&'n Node>) -> Result<NodeId, taffy::TaffyError> {
    let side = |own: Option<f64>| own.map_or(auto(), |own| length::<_, Dimension>(own as f32));
    let own = Style {
        size: Size {
            width: side(node.w),
            height: side(node.h),
        },
        flex_grow: node.grow as f32,
        ..Style::default()
    };
    let NodeContent::Flex(flex) = &node.content else {
        let is_flowing = matches!(&node.content, NodeContent::Text(text)
            if matches!(text.style.width, TextWidth::UpTo(_)));
        let own = Style {
            flex_shrink: if is_flowing { 1.0 } else { 0.0 },
            ..own
        };
        return tree.new_leaf_with_context(own, node);
    };
    let children: Result<Vec<_>, _> = flex
        .children
        .iter()
        .map(|child| plant(child, tree))
        .collect();
    tree.new_with_children(style_of(flex, own), &children?)
}

fn style_of(flex: &Flex, own: Style) -> Style {
    let [top, right, bottom, left] = flex.padding.map(|side| length(side as f32));
    Style {
        display: Display::Flex,
        flex_direction: if flex.is_column {
            FlexDirection::Column
        } else {
            FlexDirection::Row
        },
        flex_wrap: if flex.wrap {
            FlexWrap::Wrap
        } else {
            FlexWrap::NoWrap
        },
        align_items: match flex.align {
            Place::Start => AlignItems::FLEX_START,
            Place::Center => AlignItems::CENTER,
            Place::End => AlignItems::FLEX_END,
            Place::Stretch | Place::Between => AlignItems::STRETCH,
        },
        justify_content: match flex.justify {
            Place::Start | Place::Stretch => JustifyContent::FLEX_START,
            Place::Center => JustifyContent::CENTER,
            Place::End => JustifyContent::FLEX_END,
            Place::Between => JustifyContent::SPACE_BETWEEN,
        },
        gap: length(flex.gap as f32),
        padding: Rect {
            left,
            right,
            top,
            bottom,
        },
        ..own
    }
}
