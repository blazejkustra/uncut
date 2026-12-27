mod study;

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use uncut_components::Components;
use uncut_core::edit::graphic_frame;
use uncut_media::trouble;
use uncut_model::{Id, Item, Media, Project};
use uncut_render::check_node_shader;
use uncut_scene::{Command, Fonts, Resolver, Shader};
use uncut_script::{
    Edits, Folder, Graphic, Patience, Script, ScriptError, SharedResolver, Surroundings,
};

use super::placeholder::ended;
use super::{Blur, Cue, Lists, Trouble};
use crate::MediaLibrary;
use crate::drawings::Drawings;

pub use self::study::Study;

const FOLDER: &str = "graphics/";
/// Scripts that stay loaded. The one used least lately goes first.
const MOST_OPEN: usize = 16;
/// How often a file is asked whether it changed, and how long one that is missing is missed.
const LOOK_AGAIN: Duration = Duration::from_secs(1);
/// A script that took so long to fail is left alone for a while, so that the others get their turn.
const SLOW: Duration = Duration::from_millis(100);
const REST: Duration = Duration::from_secs(1);

/// Loads the scripts of a project and draws with them. One per thread.
pub(crate) struct Performer {
    library: Arc<dyn MediaLibrary>,
    resolver: SharedResolver,
    patience: Patience,
    drawings: Drawings,
    setting: Option<Setting>,
    open: HashMap<Id, Open>,
    /// What is wrong with a shader, by its source.
    shaders: HashMap<Arc<str>, Option<String>>,
    turn: u64,
}

/// What scripts see of a project.
struct Setting {
    project: Arc<Project>,
    media: Rc<BTreeSet<String>>,
    components: Rc<Components>,
}

struct Open {
    item: Arc<Item>,
    graphic: Graphic,
    script: Result<Script, Trouble>,
    files: Vec<Stamp>,
    looked: Instant,
    /// Why it rests, and until when.
    rest: Option<(Instant, Trouble)>,
    turn: u64,
}

/// A file as it was when a script read it.
#[derive(Clone, Debug, PartialEq)]
struct Stamp {
    path: PathBuf,
    changed: Option<(SystemTime, u64)>,
}

impl Performer {
    pub fn new(library: Arc<dyn MediaLibrary>, fonts: Arc<Fonts>, patience: Patience) -> Self {
        Self {
            library,
            resolver: Rc::new(RefCell::new(Resolver::new(fonts))),
            patience,
            drawings: Drawings::default(),
            setting: None,
            open: HashMap::new(),
            shaders: HashMap::new(),
            turn: 0,
        }
    }

    pub fn draw(
        &mut self,
        project: &Arc<Project>,
        cue: &Cue,
        blur: Option<Blur>,
    ) -> Result<Lists, Trouble> {
        self.enter(project);
        self.turn += 1;
        let open = self.opened(project, &cue.item)?;
        if let Some((until, trouble)) = &open.rest
            && Instant::now() < *until
        {
            return Err(trouble.clone());
        }
        let begun = Instant::now();
        let drawn = open.draw(cue, blur, project.canvas.fps);
        let drawn = drawn.and_then(|lists| self.with_good_shaders(lists));
        let trouble = drawn.as_ref().err().filter(|_| begun.elapsed() >= SLOW);
        if let Some(open) = self.open.get_mut(&cue.item.id) {
            open.rest = trouble.map(|trouble| (Instant::now() + REST, trouble.clone()));
        }
        drawn
    }

    /// Closes the graphic if a file of it isn't what it was when it was drawn.
    pub fn close_if_changed(&mut self, item: &Item) -> bool {
        let is_old = self.open.get_mut(&item.id).is_some_and(Open::has_changed);
        if is_old {
            self.open.remove(&item.id);
        }
        is_old
    }

    /// Scripts stay as they are while nothing changes that they can see.
    fn enter(&mut self, project: &Arc<Project>) {
        if let Some(setting) = &mut self.setting {
            if Arc::ptr_eq(&setting.project, project) {
                return;
            }
            let known = &setting.project;
            let is_same = known.media == project.media
                && known.theme == project.theme
                && known.canvas == project.canvas;
            if is_same {
                setting.project = Arc::clone(project);
                return;
            }
        }
        self.drawings.read(&project.media, self.library.as_ref());
        let texts = self.drawings.by_media();
        let markup = move |media: &Media| texts.get(&media.id).cloned();
        self.open.clear();
        self.setting = Some(Setting {
            project: Arc::clone(project),
            media: Rc::new(project.media.iter().map(|media| media.id.clone()).collect()),
            components: Rc::new(Components::with_markup(
                Arc::clone(project),
                Rc::new(markup),
            )),
        });
    }

    fn opened(&mut self, project: &Project, item: &Arc<Item>) -> Result<&mut Open, Trouble> {
        let is_good = self
            .open
            .get_mut(&item.id)
            .is_some_and(|open| open.still_draws(item, project));
        if !is_good {
            let open = self.load(project, item)?;
            self.open.insert(item.id.clone(), open);
            self.close_oldest();
        }
        let turn = self.turn;
        let open = self.open.get_mut(&item.id);
        let open = open.ok_or_else(|| Trouble::Unreadable("it isn't open".to_owned()))?;
        open.turn = turn;
        Ok(open)
    }

    fn load(&self, project: &Project, item: &Arc<Item>) -> Result<Open, Trouble> {
        let graphic = graphic_of(item, project)?;
        let path = self.library.file(&graphic.file);
        let path = path.ok_or_else(|| Trouble::Unreadable("the project isn't open".to_owned()))?;
        let folder = Folder::new(path.parent().unwrap_or(&path).to_path_buf());
        let script = self.script(&graphic, &folder, &path);
        let mut files: Vec<_> = folder.files().into_iter().map(Stamp::of).collect();
        if files.is_empty() {
            files.push(Stamp::of(path));
        }
        let script = script.map(|mut script| {
            script.change_elements(edits_of(item));
            script
        });
        Ok(Open {
            item: Arc::clone(item),
            graphic,
            script,
            files,
            looked: Instant::now(),
            rest: None,
            turn: self.turn,
        })
    }

    fn script(&self, graphic: &Graphic, folder: &Folder, path: &Path) -> Result<Script, Trouble> {
        if let Err(error) = std::fs::File::open(path) {
            return Err(Trouble::Unreadable(format!(
                "it can't be read: {}",
                trouble::reason(&error)
            )));
        }
        let setting = self.setting.as_ref();
        let around = Surroundings {
            folder: folder.clone(),
            media: setting.map_or_else(Rc::default, |setting| Rc::clone(&setting.media)),
            components: setting.map(|setting| Rc::clone(&setting.components) as _),
        };
        let resolver = Rc::clone(&self.resolver);
        Script::load(graphic.clone(), around, resolver, self.patience).map_err(failed)
    }

    fn close_oldest(&mut self) {
        if self.open.len() <= MOST_OPEN {
            return;
        }
        let oldest = self.open.iter().min_by_key(|(_, open)| open.turn);
        if let Some(id) = oldest.map(|(id, _)| id.clone()) {
            self.open.remove(&id);
        }
    }

    /// A shader that the GPU would refuse is the script's mistake, not one of the whole picture.
    fn with_good_shaders(&mut self, lists: Lists) -> Result<Lists, Trouble> {
        for shader in lists.iter().flat_map(|list| shaders_in(&list.commands)) {
            let problem = match self.shaders.get(&shader.wgsl) {
                Some(known) => known.clone(),
                None => {
                    let problem = check_node_shader(&shader.wgsl).err();
                    self.shaders
                        .insert(Arc::clone(&shader.wgsl), problem.clone());
                    problem
                }
            };
            if let Some(message) = problem {
                return Err(Trouble::Failed {
                    message,
                    has_loaded: true,
                });
            }
        }
        Ok(lists)
    }
}

impl Open {
    /// Takes on what doesn't need another script.
    fn still_draws(&mut self, item: &Arc<Item>, project: &Project) -> bool {
        if self.looked.elapsed() >= LOOK_AGAIN && self.has_changed() {
            return false;
        }
        if Arc::ptr_eq(&self.item, item) {
            return true;
        }
        if graphic_of(item, project).ok().as_ref() != Some(&self.graphic) {
            return false;
        }
        if let Ok(script) = &mut self.script {
            script.change_elements(edits_of(item));
        }
        self.item = Arc::clone(item);
        true
    }

    fn has_changed(&mut self) -> bool {
        self.looked = Instant::now();
        let mut files = self.files.iter();
        files.any(|known| Stamp::of(known.path.clone()) != *known)
    }

    fn draw(&mut self, cue: &Cue, blur: Option<Blur>, fps: f64) -> Result<Lists, Trouble> {
        let script = self.script.as_mut().map_err(|trouble| trouble.clone())?;
        let mut draw = |frame: f64| script.draw(frame / fps).map_err(failed);
        let (local, frame) = shown(&cue.item, cue.local);
        let is_held = local != cue.local;
        let blur = blur.filter(|_| !is_held && cue.item.motion_blur != Some(false));
        match blur {
            Some(blur) => blur.shutter.open(frame, blur.most, &mut draw),
            None => Ok(vec![draw(frame)?]),
        }
    }
}

/// The frame of an item that shows, which its last one does after its end, and that of its script.
fn shown(item: &Item, local: f64) -> (f64, f64) {
    let local = local.min(item.duration - 1.0).max(0.0);
    (local, graphic_frame(item, local))
}

impl Stamp {
    fn of(path: PathBuf) -> Self {
        let found = std::fs::metadata(&path).ok();
        let changed = found.and_then(|found| Some((found.modified().ok()?, found.len())));
        Self { path, changed }
    }
}

fn graphic_of(item: &Item, project: &Project) -> Result<Graphic, Trouble> {
    let source = item.src.as_deref().unwrap_or_default();
    let file = source.strip_prefix(FOLDER).unwrap_or(source);
    if ended(item).is_some() {
        let message = "HTML graphics are no longer supported".to_owned();
        return Err(Trouble::Unreadable(message));
    }
    let canvas = &project.canvas;
    let last = graphic_frame(item, (item.duration - 1.0).max(0.0));
    let props = item.props.as_ref().map(serde_json::to_string);
    let props = props.transpose().ok().flatten();
    Ok(Graphic {
        file: file.to_owned(),
        width: canvas.width as u32,
        height: canvas.height as u32,
        fps: canvas.fps,
        duration: (last + 1.0) / canvas.fps,
        props: props.unwrap_or_else(|| "{}".to_owned()),
    })
}

fn edits_of(item: &Item) -> Edits {
    let changes = item.elements.iter().flatten();
    let mut edits: Edits = changes
        .map(|(id, change)| (id.clone(), change.clone()))
        .collect();
    edits.sort_by(|(one, _), (other, _)| one.cmp(other));
    edits
}

fn failed(error: ScriptError) -> Trouble {
    Trouble::Failed {
        message: error.message,
        has_loaded: error.seconds.is_some(),
    }
}

fn shaders_in(commands: &[Command]) -> Vec<&Shader> {
    let mut found = Vec::new();
    for command in commands {
        match command {
            Command::Shader { shader, .. } => found.push(shader.as_ref()),
            Command::Layer(layer) => {
                found.extend(shaders_in(&layer.commands));
                found.extend(shaders_in(layer.mask.as_deref().unwrap_or_default()));
            }
            Command::Space { space, .. } => {
                found.extend(space.maps.iter().flat_map(|map| shaders_in(&map.commands)));
            }
            _ => {}
        }
    }
    found
}
