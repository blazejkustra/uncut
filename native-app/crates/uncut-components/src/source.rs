//! The components for scripts that ask for one.

use std::rc::Rc;
use std::sync::Arc;

use uncut_core::component::natural_size;
use uncut_model::{Media, Object, Project};
use uncut_scene::{ComponentDrawing, ComponentSource, ComponentUse};

use crate::drawn;
use crate::parts::{Draw, Props};
use crate::theme::ThemeStyle;

const PREFIX: &str = "component.";

/// Draws the components of a project's theme and media.
pub struct Components {
    project: Arc<Project>,
    markup: OwnedMarkup,
}

type OwnedMarkup = Rc<dyn Fn(&Media) -> Option<Arc<str>>>;

impl Components {
    pub fn new(project: Arc<Project>) -> Self {
        Self::with_markup(project, Rc::new(|_| None))
    }

    /// The same with the SVG files that components show.
    pub fn with_markup(project: Arc<Project>, markup: OwnedMarkup) -> Self {
        Self { project, markup }
    }
}

impl ComponentSource for Components {
    fn component(&self, wanted: &ComponentUse) -> Result<ComponentDrawing, String> {
        let kind = wanted.kind.strip_prefix(PREFIX).unwrap_or(wanted.kind);
        let id = format!("{PREFIX}{kind}");
        let props: Object = serde_json::from_str(wanted.props)
            .map_err(|_| format!("the props of {kind:?} are an object"))?;
        let canvas = &self.project.canvas;
        let natural = natural_size(&id, Some(&props), canvas)
            .ok_or_else(|| format!("there is no component {kind:?}"))?;
        let [w, h] = sized(wanted.size, [natural.width, natural.height]);
        let theme = ThemeStyle::of(&self.project);
        let draw = Draw {
            props: Props(Some(&props)),
            w,
            h,
            local: wanted.seconds * canvas.fps,
            fps: canvas.fps,
            duration: (wanted.duration * canvas.fps).max(1.0),
            theme: &theme,
            pictures: &|media| crate::shown(&self.project, media, self.markup.as_ref()),
        };
        let node = drawn::draw(&id, &draw)
            .ok_or_else(|| format!("{kind:?} can't be drawn in a graphic"))?;
        Ok(ComponentDrawing { node, size: [w, h] })
    }
}

/// One side alone keeps the component's shape.
fn sized(own: [Option<f64>; 2], [w, h]: [f64; 2]) -> [f64; 2] {
    match own {
        [Some(width), Some(height)] => [width, height],
        [Some(width), None] => [width, width * h / w],
        [None, Some(height)] => [height * w / h, height],
        [None, None] => [w, h],
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn component(kind: &str, props: &str, size: [Option<f64>; 2]) -> Result<[f64; 2], String> {
        let project = crate::text::tests::project(json!({}));
        let made = Components::new(Arc::new(project)).component(&ComponentUse {
            kind,
            props,
            seconds: 0.5,
            duration: 2.0,
            size,
        });
        made.map(|made| made.size)
    }

    #[test]
    fn a_graphic_gets_a_component_in_its_own_size_or_another() {
        let own = component("lower-third", "{}", [None, None]).unwrap();
        let wide = component("component.lower-third", "{}", [Some(450.0), None]).unwrap();
        assert_eq!(wide, [450.0, 450.0 * own[1] / own[0]]);
    }

    #[test]
    fn what_is_wrong_is_said() {
        let none = component("sparkle-bar", "{}", [None, None]).unwrap_err();
        assert!(none.contains("sparkle-bar"), "{none}");
        assert!(component("quote", "[]", [None, None]).is_err());
    }
}
