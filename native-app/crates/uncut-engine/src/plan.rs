//! From a moment of the edit to what the compositor draws, and the pictures it needs for that.

use std::collections::HashSet;
use std::sync::Arc;

use smallvec::smallvec;
use uncut_components::{ThemeStyle, nodes_with, text_opacity, text_rotation};
use uncut_core::clip_box::{ClipBox, Rect, Size, resting_area};
use uncut_core::moves::Motion;
use uncut_core::source::media_of;
use uncut_core::{Timeline, Visual};
use uncut_model::{Frame, Id, Item, ItemType, Media, MediaKind, Project, Transform};
use uncut_render::{Content, FramePlan, Layer, LayerId, Slot};
use uncut_scene::{Fonts, Laid, Node, NodeContent, Resolver, TextNode};

use crate::MediaLibrary;
use crate::graphics::{Insert, Lists, is_graphic, placeholder};
use crate::seen::{Seen, Unseen};
use crate::treatments::{Treatment, Treatments};

type Markup<'a> = &'a dyn Fn(&Media) -> Option<Arc<str>>;

/// Turns moments into plans. One per thread, since it remembers the lines of texts and what effects
/// draw.
pub struct Planner {
    resolver: Resolver,
    treatments: Treatments,
    library: Option<Arc<dyn MediaLibrary>>,
}

/// What shows at a moment.
pub struct Planned {
    pub plan: FramePlan,
    pub pictures: Vec<Wanted>,
    /// What the drawings show.
    pub inserts: Vec<Insert>,
    /// Items that can't be drawn, and why.
    pub problems: Vec<(Id, String)>,
    /// Graphics whose drawing isn't there yet.
    pub late: Vec<Late>,
    pub unseen: Vec<Unseen>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Late {
    pub item: Id,
    /// An earlier drawing stands in for it.
    pub has_stand_in: bool,
}

/// What a graphic shows at a moment. Where something else than its drawing is said, the lists are
/// what stands in for it, and may be empty.
pub enum Performance {
    Drawn(Lists),
    /// It isn't there yet.
    Late(Lists),
    Failed(String, Lists),
    /// It is left out, and whoever says so has told why.
    Nothing,
}

/// A picture of a media that a layer shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Wanted {
    pub layer: LayerId,
    pub media: Id,
    /// In the media, or in the reversed copy of the item's part of it.
    pub seconds: f64,
}

impl Planner {
    pub fn new(fonts: Arc<Fonts>) -> Self {
        Self {
            resolver: Resolver::new(fonts),
            treatments: Treatments::default(),
            library: None,
        }
    }

    pub(crate) fn lay_out(&mut self, text: &TextNode) -> Arc<Laid> {
        self.resolver.lay_out(text)
    }

    /// Cutouts and blurred faces come from what the library knows of the footage.
    pub fn seeing(self, library: Arc<dyn MediaLibrary>) -> Self {
        Self {
            library: Some(library),
            ..self
        }
    }

    /// `markup` answers with the text of an SVG file, `None` when it can't be read. Graphics are left
    /// out.
    pub fn plan(&mut self, timeline: &Timeline, frame: Frame, markup: Markup) -> Planned {
        self.plan_with(timeline, frame, markup, &mut |_| Performance::Nothing)
    }

    /// The same with the graphics.
    pub fn plan_with(
        &mut self,
        timeline: &Timeline,
        frame: Frame,
        markup: Markup,
        perform: &mut dyn FnMut(&Visual) -> Performance,
    ) -> Planned {
        let project = timeline.project();
        let canvas = (project.canvas.width as u32, project.canvas.height as u32);
        let mut planned = Planned {
            plan: FramePlan {
                canvas,
                background: background_of(project),
                layers: Vec::new(),
            },
            pictures: Vec::new(),
            inserts: Vec::new(),
            problems: Vec::new(),
            late: Vec::new(),
            unseen: Vec::new(),
        };
        self.treatments.begin(project);
        let visuals = timeline.visuals_at(frame);
        let doubles = doubles_in(&visuals);
        for visual in visuals {
            let content = match drawn(&visual, project, markup) {
                Drawn::Nothing => continue,
                Drawn::Footage(media) => {
                    planned.pictures.push(Wanted {
                        layer: LayerId {
                            item: visual.item.id.clone(),
                            slot: Slot::Picture,
                        },
                        media,
                        seconds: visual.source,
                    });
                    Content::Footage
                }
                Drawn::Nodes(nodes) => match self.resolver.resolve(&nodes, canvas) {
                    Ok(list) => Content::Nodes(smallvec![list]),
                    Err(error) => {
                        let id = &visual.item.id;
                        let name = visual.item.name.as_ref().unwrap_or(id);
                        let message = format!("\"{name}\" couldn't be drawn: {error}");
                        planned.problems.push((id.clone(), message));
                        continue;
                    }
                },
                Drawn::Graphic => {
                    let performance = perform(&visual);
                    let has_failed = matches!(performance, Performance::Failed(..));
                    let mut lists = planned.performed(&visual.item, performance);
                    if lists.is_empty() && has_failed {
                        lists = self.stand_in(&visual.item, canvas);
                    }
                    if lists.is_empty() {
                        continue;
                    }
                    Content::Nodes(lists.into())
                }
            };
            let treatment = match content {
                Content::Footage => self.treatments.of(&visual, project),
                _ => Treatment::default(),
            };
            let seen = self.seen(&visual, project, &treatment);
            let item = &visual.item.id;
            planned
                .unseen
                .extend(seen.missing.iter().map(|needs| Unseen {
                    item: item.clone(),
                    needs: *needs,
                }));
            let hides_its_double = seen.lacks_matte() && doubles.contains(item);
            if hides_its_double {
                planned.pictures.retain(|wanted| wanted.layer.item != *item);
                continue;
            }
            let layer = Layer {
                faces: seen.faces,
                matte: seen.matte,
                effects: treatment.effects,
                shaders: treatment.shaders,
                ..layer_of(visual, content, project)
            };
            if let Content::Nodes(lists) = &layer.content {
                planned.inserts.extend(Insert::of(&layer.item, lists));
            }
            planned.plan.layers.push(layer);
        }
        planned
    }

    fn seen(&self, visual: &Visual, project: &Project, treatment: &Treatment) -> Seen {
        match (&self.library, &treatment.effects) {
            (Some(library), Some(effects)) => Seen::of(library.as_ref(), visual, project, effects),
            _ => Seen::default(),
        }
    }

    /// For a graphic that never drew anything.
    fn stand_in(&mut self, item: &Item, canvas: (u32, u32)) -> Lists {
        let node = placeholder(item, canvas);
        let list = node.and_then(|node| self.resolver.resolve(&[node], canvas).ok());
        list.into_iter().collect()
    }
}

/// The clips that show the same moment of the same footage as one further down, as somebody does who
/// stands before a title.
fn doubles_in(visuals: &[Visual]) -> HashSet<Id> {
    let is_same = |one: &Visual, other: &Visual| {
        one.item.media.is_some() && one.item.media == other.item.media && one.source == other.source
    };
    let doubles = visuals.iter().enumerate().filter(|(index, visual)| {
        let mut below = visuals[..*index].iter();
        below.any(|other| is_same(visual, other))
    });
    doubles.map(|(_, visual)| visual.item.id.clone()).collect()
}

impl Planned {
    fn performed(&mut self, item: &Item, performance: Performance) -> Lists {
        match performance {
            Performance::Drawn(lists) => lists,
            Performance::Late(lists) => {
                self.late.push(Late {
                    item: item.id.clone(),
                    has_stand_in: !lists.is_empty(),
                });
                lists
            }
            Performance::Failed(message, lists) => {
                self.problems.push((item.id.clone(), message));
                lists
            }
            Performance::Nothing => Lists::new(),
        }
    }
}

enum Drawn {
    Nothing,
    Footage(Id),
    Nodes(Vec<Node>),
    Graphic,
}

fn drawn(visual: &Visual, project: &Project, markup: Markup) -> Drawn {
    let item = &visual.item;
    if is_graphic(item) {
        return Drawn::Graphic;
    }
    if item.item_type != ItemType::Clip {
        let nodes = nodes_with(visual, project, markup);
        return if nodes.is_empty() {
            Drawn::Nothing
        } else {
            Drawn::Nodes(nodes)
        };
    }
    let Some(media) = picture_of(item, project) else {
        return Drawn::Nothing;
    };
    if !is_drawing(media) {
        return Drawn::Footage(media.id.clone());
    }
    let place = visual.clip_box.map(|clip_box| clip_box.content);
    match (markup(media), place) {
        (Some(markup), Some(place)) => Drawn::Nodes(vec![drawing(markup, place)]),
        _ => Drawn::Nothing,
    }
}

/// The media whose decoded frames an item shows.
pub(crate) fn footage_of<'a>(item: &Item, project: &'a Project) -> Option<&'a Media> {
    let is_clip = item.item_type == ItemType::Clip;
    let media = picture_of(item, project).filter(|_| is_clip)?;
    (!is_drawing(media)).then_some(media)
}

fn picture_of<'a>(item: &Item, project: &'a Project) -> Option<&'a Media> {
    media_of(project, item).filter(|media| media.kind != MediaKind::Audio)
}

/// An SVG file, drawn again at every size.
pub(crate) fn is_drawing(media: &Media) -> bool {
    media.kind == MediaKind::Image && media.path.to_ascii_lowercase().ends_with(".svg")
}

fn drawing(markup: Arc<str>, place: Rect) -> Node {
    Node::new(NodeContent::Svg { markup }).at(place.x, place.y, place.w, place.h)
}

fn layer_of(visual: Visual, content: Content, project: &Project) -> Layer {
    let resting_area = match content {
        Content::Footage => resting_area_of(&visual, project),
        _ => None,
    };
    let kind = visual.item.item_type;
    let is_component = kind == ItemType::Component;
    let clip_box = visual.clip_box.map(|clip_box| ClipBox {
        // A component has the corners it draws itself, and may draw past its box.
        radius: if is_component { 0.0 } else { clip_box.radius },
        ..clip_box
    });
    let (opacity, motion) = match kind {
        ItemType::Text => {
            let opacity = visual.opacity * text_opacity(&visual);
            let turned = text_rotation(&visual.item) + visual.motion.rotate.unwrap_or(0.0);
            let motion = Motion {
                rotate: Some(turned),
                ..visual.motion
            };
            (opacity, motion)
        }
        ItemType::Graphic => (visual.opacity, visual.motion),
        ItemType::Component => (visual.opacity, motion_of_component(&visual)),
        _ => (visual.opacity, turned_with_its_box(&visual)),
    };
    Layer {
        item: visual.item.id.clone(),
        content,
        clip_box,
        resting_area,
        opacity,
        motion,
        cut: visual.cut,
        effects: None,
        faces: Vec::new(),
        matte: None,
        shaders: Vec::new(),
        local: visual.local,
        seconds: visual.local / project.canvas.fps,
    }
}

fn turned_with_its_box(visual: &Visual) -> Motion {
    let degrees = visual.clip_box.and_then(|_| rotation_of(&visual.item));
    Motion {
        rotate: degrees.filter(|degrees| *degrees != 0.0),
        ..Motion::default()
    }
}

/// Its nodes are drawn where they moved to, and as far as they are uncovered.
fn motion_of_component(visual: &Visual) -> Motion {
    let still = turned_with_its_box(visual);
    let turned = still.rotate.unwrap_or(0.0) + visual.motion.rotate.unwrap_or(0.0);
    Motion {
        scale: visual.motion.scale,
        blur: visual.motion.blur,
        fade: visual.motion.fade,
        rotate: (turned != 0.0).then_some(turned),
        ..still
    }
}

/// How far an item itself is turned, in degrees.
pub(crate) fn rotation_of(item: &Item) -> Option<f64> {
    item.transform.as_ref()?.rotate
}

fn resting_area_of(visual: &Visual, project: &Project) -> Option<Rect> {
    let picture = Size::of_media(media_of(project, &visual.item)?);
    let untouched = Transform::new();
    let transform = visual.item.transform.as_ref().unwrap_or(&untouched);
    let rest = resting_area(transform, &project.canvas, picture);
    let grown = visual.clip_box.map_or(1.0, |clip_box| clip_box.grown);
    Some(rest.scaled_about(rest.middle(), grown))
}

fn background_of(project: &Project) -> [f32; 4] {
    let own = project.canvas.background.as_deref();
    ThemeStyle::of(project).color(own, "#000").premultiplied()
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use uncut_model::JsonField;

    use super::*;

    const DRAWING: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 4 3"/>"#;

    fn planned(over: Value, main: Value, frame: Frame) -> Planned {
        let project = json!({
            "format": "uncut/0",
            "name": "Plans",
            "canvas": { "width": 1920, "height": 1080, "fps": 30, "background": "#ff0000" },
            "media": [
                {
                    "id": "film", "kind": "video", "name": "Film", "path": "film.mp4",
                    "probe": { "frames": 900, "width": 1920, "height": 1080 },
                },
                {
                    "id": "logo", "kind": "image", "name": "Logo", "path": "Logo.SVG",
                    "probe": { "width": 400, "height": 300 },
                },
            ],
            "tracks": [
                { "id": "over", "kind": "video", "name": "Over", "items": over },
                { "id": "main", "kind": "video", "role": "main", "name": "Main", "items": main },
            ],
        });
        let project = Project::from_value(project).expect("a project");
        let timeline = Timeline::new(&Arc::new(project));
        let markup = |_: &Media| Some(Arc::from(DRAWING));
        Planner::new(Fonts::load(&[])).plan(&timeline, frame, &markup)
    }

    fn film(more: Value) -> Value {
        let mut clip =
            json!({ "id": "clip", "type": "clip", "media": "film", "in": 30, "duration": 60 });
        let fields = clip.as_object_mut().expect("an object");
        fields.extend(more.as_object().cloned().unwrap_or_default());
        clip
    }

    #[test]
    fn footage_asks_for_its_picture() {
        let planned = planned(json!([]), json!([film(json!({}))]), 15.0);
        assert_eq!(planned.plan.background, [1.0, 0.0, 0.0, 1.0]);
        assert!(matches!(planned.plan.layers[0].content, Content::Footage));
        let [wanted] = &planned.pictures[..] else {
            panic!("{:?}", planned.pictures);
        };
        assert_eq!(
            (wanted.layer.item.as_str(), wanted.media.as_str()),
            ("clip", "film")
        );
        assert_eq!(wanted.seconds, 1.5);
    }

    #[test]
    fn footage_only_fades() {
        let pop = json!({ "module": "move.pop", "duration": 20 });
        let clip = film(json!({ "animation": { "in": pop } }));
        let planned = planned(json!([]), json!([clip]), 5.0);
        assert_eq!(planned.plan.layers[0].motion, Motion::default());
    }

    #[test]
    fn a_text_brings_its_own_turn_and_opacity() {
        let text = json!([{
            "id": "title", "type": "text", "text": "Hi", "start": 0, "duration": 60,
            "transform": { "opacity": 0.5, "rotate": 370 },
        }]);
        let planned = planned(text, json!([film(json!({}))]), 15.0);
        assert!(planned.problems.is_empty());
        let title = &planned.plan.layers[1];
        assert_eq!((title.opacity, title.motion.rotate), (0.5, Some(10.0)));
        assert!(title.clip_box.is_none() && matches!(title.content, Content::Nodes(_)));
    }

    #[test]
    fn an_svg_is_drawn_and_not_decoded() {
        let logo = json!([{
            "id": "logo", "type": "clip", "media": "logo", "start": 0, "in": 0, "duration": 60,
            "transform": { "x": 100, "y": 100, "w": 400, "h": 600, "fit": "contain" },
        }]);
        let planned = planned(logo, json!([film(json!({}))]), 15.0);
        assert_eq!(planned.pictures.len(), 1);
        let Content::Nodes(lists) = &planned.plan.layers[1].content else {
            panic!("not drawn");
        };
        assert_eq!(lists[0].frame.size, [400.0, 300.0]);
        assert_eq!(lists[0].frame.place.translation().to_point().y, 250.0);
    }
}
