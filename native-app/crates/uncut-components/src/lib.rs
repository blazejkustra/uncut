//! What isn't footage, as drawing nodes: texts and colour grounds. The other drawn components and
//! caption cards draw nothing yet.

mod markup;
mod solid;
mod text;
mod theme;

use uncut_core::Visual;
use uncut_core::component::SOLID;
use uncut_model::{ItemType, Project};
use uncut_scene::Node;

pub use text::{text_opacity, text_rotation};
pub use theme::ThemeStyle;

/// The nodes of an item that isn't footage. Its motion and opacity are left to the compositor, except
/// words and characters that arrive one by one. So are the opacity and the turn of a text.
pub fn nodes(visual: &Visual, project: &Project) -> Vec<Node> {
    let theme = ThemeStyle::of(project);
    match visual.item.item_type {
        ItemType::Text => vec![text::text_node(visual, project, &theme)],
        ItemType::Component if visual.item.component.as_deref() == Some(SOLID) => {
            vec![solid::solid_node(visual, project, &theme)]
        }
        _ => Vec::new(),
    }
}
