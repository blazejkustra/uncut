//! The drawn components, one file each. All are pure functions of what `Draw` holds.

mod agent_log;
mod before_after;
mod callout;
mod chart;
mod checklist;
mod code_block;
mod compare_table;
mod countdown;
mod device_frame;
mod end_card;
mod follow;
mod follow_card;
mod image_frame;
mod lower_third;
mod map_pin;
mod price_tag;
mod progress_bar;
mod quote;
mod rating;
mod shape;
mod social_button;
mod steps;
mod sticker;
mod subscribe;
mod terminal;

use uncut_scene::Node;

use crate::parts::Draw;

type Drawing = fn(&Draw) -> Node;

const DRAWINGS: [(&str, Drawing); 25] = [
    ("component.shape", shape::draw),
    ("component.lower-third", lower_third::draw),
    ("component.callout", callout::draw),
    ("component.progress-bar", progress_bar::draw),
    ("component.countdown", countdown::draw),
    ("component.subscribe", subscribe::draw),
    ("component.sticker", sticker::draw),
    ("component.image-frame", image_frame::draw),
    ("component.quote", quote::draw),
    ("component.before-after", before_after::draw),
    ("component.social-button", social_button::draw),
    ("component.follow", follow::draw),
    ("component.follow-card", follow_card::draw),
    ("component.checklist", checklist::draw),
    ("component.steps", steps::draw),
    ("component.rating", rating::draw),
    ("component.price-tag", price_tag::draw),
    ("component.map-pin", map_pin::draw),
    ("component.end-card", end_card::draw),
    ("component.device-frame", device_frame::draw),
    ("component.code-block", code_block::draw),
    ("component.terminal", terminal::draw),
    ("component.chart", chart::draw),
    ("component.agent-log", agent_log::draw),
    ("component.compare-table", compare_table::draw),
];

/// The component in its own box, from the box's top left corner. `None` when there is no such one.
pub fn draw(component: &str, draw: &Draw) -> Option<Node> {
    let known = DRAWINGS.iter().find(|(name, _)| *name == component)?;
    let mut node = known.1(draw);
    draw.theme.dress(&mut node);
    Some(node)
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use uncut_core::component::natural_size;

    use super::*;

    #[test]
    fn every_drawing_belongs_to_a_component_with_a_size() {
        let project = crate::text::tests::project(json!({}));
        for (id, _) in DRAWINGS {
            assert!(natural_size(id, None, &project.canvas).is_some(), "{id}");
        }
    }
}
