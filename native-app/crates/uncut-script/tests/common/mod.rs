#![allow(dead_code, reason = "not every test file uses all of it")]

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;

use tempfile::TempDir;
use uncut_scene::{Fonts, Node, Resolver};
use uncut_script::{
    Drawn, Folder, Graphic, Patience, Script, ScriptError, SharedResolver, Surroundings,
};

/// A project's folder with scripts, and what they can see from there.
pub struct Desk {
    pub folder: TempDir,
    pub resolver: SharedResolver,
}

impl Desk {
    pub fn new() -> Self {
        let folder = tempfile::tempdir().expect("a folder");
        fs::create_dir(folder.path().join("graphics")).expect("graphics/");
        Self {
            folder,
            resolver: Rc::new(RefCell::new(Resolver::new(Fonts::load(&[])))),
        }
    }

    pub fn graphics(&self) -> PathBuf {
        self.folder.path().join("graphics")
    }

    pub fn write(&self, name: &str, source: &str) {
        fs::write(self.graphics().join(name), source).expect("a written file");
    }

    pub fn graphic(&self) -> Graphic {
        Graphic {
            file: "title.js".to_owned(),
            width: 1920,
            height: 1080,
            fps: 30.0,
            duration: 4.0,
            props: "{}".to_owned(),
        }
    }

    pub fn around(&self) -> Surroundings {
        Surroundings {
            folder: Folder::new(self.graphics()),
            media: Rc::new(BTreeSet::from(["m-1".to_owned()])),
            components: None,
        }
    }

    pub fn load(&self, source: &str) -> Result<Script, ScriptError> {
        self.write("title.js", source);
        Script::load(
            self.graphic(),
            self.around(),
            self.resolver.clone(),
            Patience::Preview,
        )
    }

    /// What a function body draws at a moment.
    pub fn draw(&self, body: &str, seconds: f64) -> Result<Drawn, ScriptError> {
        self.load(&whole(body))?.evaluate(seconds)
    }

    pub fn node(&self, body: &str) -> Node {
        let mut nodes = self.draw(body, 0.0).expect("nodes").nodes;
        assert_eq!(nodes.len(), 1);
        nodes.remove(0)
    }

    pub fn refusal(&self, body: &str) -> String {
        match self.draw(body, 0.0) {
            Ok(drawn) => panic!("{body} gave {drawn:?}"),
            Err(error) => error.to_string(),
        }
    }
}

pub fn whole(body: &str) -> String {
    format!(
        "import * as uncut from \"uncut\";\n\
         const {{ group, row, column, rect, ellipse, path, arc, text, image, svg, footage, shader, \
         component, confetti, particles, spring, springs, keys, progress, ease, mix, clamp, random, \
         noise, measure, textPoints, typewriter, countUp, formatNumber, camera, cursorPath, \
         scene3d, group3d, box3d, plane3d, sphere3d, cylinder3d, ring3d, text3d, path3d, globe, \
         globePoint, ui }} = uncut;\n\
         export default function render(t, info) {{\n{body}\n}}\n"
    )
}
