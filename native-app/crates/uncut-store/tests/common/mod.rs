#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};
use uncut_model::{Item, JsonField, Modules, Op, Project};
use uncut_store::history::{Author, Cursor, HISTORY_FILE, NewRow, RowKind};
use uncut_store::{NewProject, OpenProject, ProjectError, Projects, Recents};

pub const SPEC: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../spec");

pub fn projects(data_folder: &Path) -> Projects {
    let modules = Path::new(SPEC).join("modules/builtin");
    let modules = Modules::load(&modules).expect("the built-in modules load");
    Projects::new(Arc::new(modules), Recents::in_folder(data_folder))
}

/// A folder for projects, removed after the test.
pub struct Place {
    root: tempfile::TempDir,
    pub projects: Projects,
}

impl Place {
    pub fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let projects = projects(&root.path().join("data"));
        Self { root, projects }
    }

    pub fn path(&self) -> PathBuf {
        self.root.path().canonicalize().unwrap()
    }

    pub fn create(&self, name: &str) -> Editor {
        let new = NewProject::new(self.path(), name);
        Editor(self.projects.create(&new).unwrap())
    }

    pub fn open(&self, name: &str) -> Editor {
        Editor(self.projects.open(&self.folder(name)).unwrap())
    }

    pub fn folder(&self, name: &str) -> PathBuf {
        self.path().join(format!("{name}.uncut"))
    }

    pub fn history(&self, name: &str) -> PathBuf {
        self.folder(name).join(HISTORY_FILE)
    }
}

pub fn title(id: &str, start: u32) -> Value {
    json!({
        "id": id,
        "type": "text",
        "start": start,
        "duration": 30,
        "text": id,
        "transform": {"x": 100, "y": 100},
        "style": {"preset": "text.title", "size": 120},
    })
}

pub fn with_title(project: &Project, id: &str) -> Arc<Project> {
    let mut project = project.clone();
    let texts = Arc::make_mut(&mut project.tracks[0]);
    let start = texts.items.len() as u32 * 30;
    let item = Item::from_value(title(id, start)).unwrap();
    texts.items.push(Arc::new(item));
    Arc::new(project)
}

pub fn renamed(project: &Project, name: &str) -> Arc<Project> {
    let mut project = project.clone();
    project.name = name.to_string();
    Arc::new(project)
}

/// Saves edits, undo and redo, as an editing session will.
pub struct Editor(pub OpenProject);

impl Editor {
    pub fn save(&mut self, project: Arc<Project>, label: &str) -> Result<(), ProjectError> {
        let revision = self.0.revision() + 1;
        let mut cursor = self.0.cursor().clone();
        cursor.past.push(self.0.revision());
        cursor.future.clear();
        let op = json!({"op": "update_project", "set": {"name": project.name}});
        let row = NewRow {
            summary: Some(label.to_string()),
            lines: vec![label.to_string()],
            ops: Some(vec![Op::from_value(op).unwrap()]),
            ..NewRow::new(revision, RowKind::Edit, Author::User, label)
        };
        self.0.save(project, &row, cursor)
    }

    pub fn add_title(&mut self, id: &str) {
        let project = with_title(self.0.project(), id);
        self.save(project, &format!("Add {id}")).unwrap();
    }

    pub fn undo(&mut self) {
        let mut cursor = self.0.cursor().clone();
        let target = cursor.past.pop().unwrap();
        cursor.future.push(self.0.revision());
        self.step(RowKind::Undo, "Undo", target, cursor);
    }

    pub fn redo(&mut self) {
        let mut cursor = self.0.cursor().clone();
        let target = cursor.future.pop().unwrap();
        cursor.past.push(self.0.revision());
        self.step(RowKind::Redo, "Redo", target, cursor);
    }

    fn step(&mut self, kind: RowKind, label: &str, target: i64, cursor: Cursor) {
        let project = self.0.restore(target).unwrap().project;
        let row = NewRow {
            target: Some(target),
            ..NewRow::new(self.0.revision() + 1, kind, Author::User, label)
        };
        self.0.save(project, &row, cursor).unwrap();
    }

    pub fn titles(&self) -> Vec<&str> {
        let items = &self.0.project().tracks[0].items;
        items.iter().map(|item| item.id.as_str()).collect()
    }
}
