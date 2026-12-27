//! What there is to know about a script before anyone sees it.

use uncut_scene::{FontName, Form, Node, NodeBox, NodeContent, Solid, TextNode};
use uncut_script::{FoundElements, check, found_elements};

use super::*;

/// How long a script runs that isn't on the timeline yet, in seconds.
const TRIAL: f64 = 4.0;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Study {
    /// The first font of every text that names one.
    pub fonts: Vec<String>,
    pub elements: FoundElements,
}

impl Performer {
    /// Draws a file of `graphics/` at several moments. The same moment has to come out the same
    /// twice, and the GPU has to take its shaders. An error says what to change.
    pub fn try_out(&mut self, project: &Arc<Project>, file: &str) -> Result<Study, String> {
        let canvas = &project.canvas;
        let graphic = Graphic {
            file: file.to_owned(),
            width: canvas.width as u32,
            height: canvas.height as u32,
            fps: canvas.fps,
            duration: TRIAL,
            props: "{}".to_owned(),
        };
        self.study(project, &graphic)
    }

    /// The same for one that is on the timeline.
    pub fn study_item(&mut self, project: &Arc<Project>, item: &Item) -> Result<Study, String> {
        let graphic = graphic_of(item, project).map_err(|trouble| trouble.to_string())?;
        self.study(project, &graphic)
    }

    /// The parts of a graphic as its script has them, without what the item changes.
    pub fn elements(
        &mut self,
        project: &Arc<Project>,
        item: &Item,
    ) -> Result<FoundElements, String> {
        self.enter(project);
        let graphic = graphic_of(item, project).map_err(|trouble| trouble.to_string())?;
        let script = Script::load(
            graphic.clone(),
            self.around(&graphic)?,
            Rc::clone(&self.resolver),
            self.patience,
        );
        let found = script.and_then(|script| found_elements(&script));
        found.map_err(|error| error.to_string())
    }

    /// Where the named nodes of a graphic are at a frame of its item.
    pub fn boxes(
        &mut self,
        project: &Arc<Project>,
        item: &Arc<Item>,
        local: f64,
    ) -> Result<Vec<NodeBox>, String> {
        self.enter(project);
        self.turn += 1;
        let open = self.opened(project, item);
        let open = open.map_err(|trouble| trouble.to_string())?;
        let script = open.script.as_ref();
        let script = script.map_err(ToString::to_string)?;
        let (_, frame) = shown(item, local);
        let boxes = script.boxes(frame / project.canvas.fps);
        boxes.map_err(|error| error.to_string())
    }

    fn around(&self, graphic: &Graphic) -> Result<Surroundings, String> {
        let setting = self.setting.as_ref();
        let (setting, path) = setting
            .zip(self.library.file(&graphic.file))
            .ok_or("the project isn't open")?;
        Ok(Surroundings {
            folder: Folder::new(path.parent().unwrap_or(&path).to_path_buf()),
            media: Rc::clone(&setting.media),
            components: Some(Rc::clone(&setting.components) as _),
        })
    }

    fn study(&mut self, project: &Arc<Project>, graphic: &Graphic) -> Result<Study, String> {
        self.enter(project);
        let around = self.around(graphic)?;
        let drawn = check(graphic, &around, &self.resolver).map_err(|error| error.to_string())?;
        let mut fonts = BTreeSet::new();
        for (seconds, drawn) in &drawn {
            each_text(&drawn.nodes, &mut |text| {
                let lists = text.spans.iter().filter_map(|span| span.fonts.as_ref());
                for list in std::iter::once(&text.style.fonts).chain(lists) {
                    if let Some(FontName::Named(name)) = list.first() {
                        fonts.insert(name.to_string());
                    }
                }
            });
            let size = (graphic.width, graphic.height);
            let list = self.resolver.borrow_mut().resolve(&drawn.nodes, size);
            let list = list.map_err(|error| error.to_string());
            let good = list.and_then(|list| {
                let good = self.with_good_shaders(vec![list]);
                good.map_err(|trouble| trouble.to_string())
            });
            good.map_err(|why| format!("{} at t = {seconds:.2}: {why}", graphic.file))?;
        }
        let resolver = Rc::clone(&self.resolver);
        let script = Script::load(graphic.clone(), around, resolver, self.patience);
        let elements = script.and_then(|script| found_elements(&script));
        Ok(Study {
            fonts: fonts.into_iter().collect(),
            elements: elements.map_err(|error| error.to_string())?,
        })
    }
}

fn each_text(nodes: &[Node], see: &mut dyn FnMut(&TextNode)) {
    for node in nodes {
        match &node.content {
            NodeContent::Text(text) => see(text),
            NodeContent::Group { children, mask, .. } => {
                each_text(children, see);
                if let Some(mask) = mask {
                    each_text(std::slice::from_ref(mask), see);
                }
            }
            NodeContent::Flex(flex) => each_text(&flex.children, see),
            NodeContent::Space(space) => each_text_in_space(&space.solids, see),
            _ => {}
        }
    }
}

fn each_text_in_space(solids: &[Solid], see: &mut dyn FnMut(&TextNode)) {
    for solid in solids {
        if let Some(map) = &solid.material.map {
            each_text(std::slice::from_ref(map), see);
        }
        match &solid.form {
            Form::Letters(letters) => see(&letters.text),
            Form::Group(solids) => each_text_in_space(solids, see),
            _ => {}
        }
    }
}
