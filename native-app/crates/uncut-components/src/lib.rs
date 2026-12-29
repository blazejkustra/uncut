//! What isn't footage, as drawing nodes: texts, colour grounds and the drawn components.

mod drawn;
mod glyphs;
mod marks;
mod markup;
mod parts;
mod solid;
mod source;
mod stickers;
mod text;
mod theme;
mod words;

use std::sync::Arc;

use uncut_core::Visual;
use uncut_core::clip_box::Size;
use uncut_core::component::SOLID;
use uncut_model::{ItemType, Media, MediaKind, Project};
use uncut_scene::{Node, PictureRef};

use crate::parts::{Draw, Props, Shown, Source, clipped};

pub use glyphs::platform_name;
pub use markup::places;
pub use source::Components;
pub use stickers::{STICKER_GROUPS, Sticker, StickerLook, search_stickers, stickers};
pub use text::{text_opacity, text_rotation};
pub use theme::ThemeStyle;

/// Answers with the text of an SVG file, `None` when it can't be read.
pub type Markup<'a> = &'a dyn Fn(&Media) -> Option<Arc<str>>;

/// The nodes of an item that isn't footage. Its opacity is left to the compositor, and so are the
/// motion and the turn of a text, except words and characters that arrive one by one.
pub fn nodes(visual: &Visual, project: &Project) -> Vec<Node> {
    nodes_with(visual, project, &|_| None)
}

/// The same with the SVG files that components show.
pub fn nodes_with(visual: &Visual, project: &Project, markup: Markup) -> Vec<Node> {
    let theme = ThemeStyle::of(project);
    match visual.item.item_type {
        ItemType::Text => vec![text::text_node(visual, project, &theme)],
        ItemType::Component if visual.item.component.as_deref() == Some(SOLID) => {
            vec![solid::solid_node(visual, project, &theme)]
        }
        ItemType::Component => {
            let node = component_node(visual, project, &theme, markup);
            node.into_iter().collect()
        }
        _ => Vec::new(),
    }
}

fn component_node(
    visual: &Visual,
    project: &Project,
    theme: &ThemeStyle,
    markup: Markup,
) -> Option<Node> {
    let item = &visual.item;
    let area = visual.clip_box?.area;
    let draw = Draw {
        props: Props(item.props.as_ref()),
        w: area.w,
        h: area.h,
        local: visual.local,
        fps: project.canvas.fps,
        duration: item.duration.max(1.0),
        theme,
        pictures: &|id| shown(project, id, markup),
    };
    let node = drawn::draw(item.component.as_deref()?, &draw)?;
    Some(Node {
        is_on_pixels: true,
        ..moved(node, visual)
    })
}

/// A component in its box, with the moves and the scale of its item. Unlike a text it can't leave
/// them to the compositor, which passes them over for everything that has a box.
fn moved(node: Node, visual: &Visual) -> Node {
    let motion = &visual.motion;
    let Some(clip_box) = visual.clip_box else {
        return node;
    };
    let area = clip_box.area;
    let shift = [motion.dx, motion.dy];
    if motion.reveal >= 1.0 && clip_box.scale == 1.0 {
        let node = node.at(area.x, area.y, area.w, area.h);
        return Node { shift, ..node };
    }
    let node = node.at(0.0, 0.0, area.w, area.h);
    let shown = if motion.reveal < 1.0 {
        uncovered(node, area.w, area.h, motion.reveal)
    } else {
        node
    };
    let middle = [area.x + area.w / 2.0, area.y + area.h / 2.0];
    Node {
        anchor: [0.5, 0.5],
        scale: [clip_box.scale; 2],
        shift,
        ..Node::group(vec![shown]).at(middle[0], middle[1], area.w, area.h)
    }
}

/// The left share of a component, with room for shadows on the sides that don't move.
fn uncovered(node: Node, w: f64, h: f64, share: f64) -> Node {
    let (left, above) = (w * 0.05, h * 0.2);
    let window = [-left, -above, left + w * share.max(0.0), h + 2.0 * above];
    clipped(window, 0.0, vec![node.at(left, above, w, h)])
}

/// The picture of a media, `None` when it has none that can be shown.
fn shown(project: &Project, id: &str, markup: Markup) -> Option<Shown> {
    let media = project.media.iter().find(|media| media.id == *id)?;
    if media.kind != MediaKind::Image {
        return None;
    }
    let is_drawing = media.path.to_ascii_lowercase().ends_with(".svg");
    let source = if is_drawing {
        Source::Drawing(markup(media)?)
    } else {
        Source::Picture(PictureRef::Media {
            id: id.to_owned(),
            seconds: 0.0,
        })
    };
    Some(Shown {
        source,
        size: Size::of_media(media),
    })
}
