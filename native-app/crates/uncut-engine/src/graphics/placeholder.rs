//! What the preview shows for a graphic that only older versions of Uncut drew.

use std::sync::Arc;

use uncut_core::ended::is_ended;
use uncut_core::text::SHIPPED_SANS;
use uncut_model::Item;
use uncut_scene::{
    Color, Fill, FontName, Node, NodeContent, Panel, TextAlign, TextNode, TextStyle, TextWidth,
};

const LETTERS: Color = Color([1.0, 1.0, 1.0, 1.0]);
const PANEL: Color = Color([0.04, 0.04, 0.05, 0.85]);
/// Shares of the canvas's shorter side.
const SIZE: f64 = 0.035;
const PADDING: [f64; 2] = [0.04, 0.03];
const RADIUS: f64 = 0.02;
/// Of the canvas's width.
const WIDEST: f64 = 0.7;

/// The file of a graphic whose format has ended.
pub(crate) fn ended(item: &Item) -> Option<&str> {
    item.src.as_deref().filter(|_| is_ended(item))
}

pub(crate) fn placeholder(item: &Item, (width, height): (u32, u32)) -> Option<Node> {
    let file = ended(item)?;
    let (width, height) = (f64::from(width), f64::from(height));
    let side = width.min(height);
    let text = TextNode {
        text: format!("{file}\nFrom an older version of Uncut").into(),
        style: TextStyle {
            fonts: Arc::new([FontName::named(SHIPPED_SANS), FontName::AnySans]),
            size: SIZE * side,
            weight: 500.0,
            italic: false,
            line_height: 1.4,
            letter_spacing: 0.0,
            tabular: false,
            align: TextAlign::Center,
            width: TextWidth::UpTo(WIDEST * width),
            max_lines: None,
        },
        spans: Arc::new([]),
        fill: Fill::Solid(LETTERS),
        stroke: None,
        shadow: None,
        panel: Some(Panel {
            fill: Fill::Solid(PANEL),
            padding: PADDING.map(|share| share * side),
            radius: RADIUS * side,
            around_lines: false,
        }),
        parts: Vec::new(),
    };
    Some(Node {
        x: width / 2.0,
        y: height / 2.0,
        anchor: [0.5; 2],
        ..Node::new(NodeContent::Text(Box::new(text)))
    })
}
