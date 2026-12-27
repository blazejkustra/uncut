use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use rquickjs::{
    CatchResultExt, CaughtError, Ctx, Error, Function, Module, Object, Persistent, Value,
};
use uncut_scene::{ComponentSource, DrawList, Node, NodeBox, Resolver};

use crate::decode::{Decoder, Element};
use crate::elements::{Edits, edited};
use crate::error::ScriptError;
use crate::folder::Folder;
use crate::host::{self, Clock};
use crate::sandbox::{Sandbox, explained, prepare};

/// The resolver of the thread that draws, whose fonts scripts measure with.
pub type SharedResolver = Rc<RefCell<Resolver>>;

/// What a script can name besides its own nodes.
#[derive(Clone)]
pub struct Surroundings {
    pub folder: Folder,
    /// The ids of the project's media.
    pub media: Rc<BTreeSet<String>>,
    pub components: Option<Rc<dyn ComponentSource>>,
}

/// One use of a script in a film.
#[derive(Clone, Debug, PartialEq)]
pub struct Graphic {
    /// Of the file in `graphics/`.
    pub file: String,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    /// In seconds.
    pub duration: f64,
    /// A JSON object that goes over the script's own `props`.
    pub props: String,
}

/// How long one moment may take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Patience {
    Preview,
    Export,
}

impl Patience {
    fn most(self) -> Duration {
        match self {
            Self::Preview => Duration::from_millis(250),
            Self::Export => Duration::from_secs(5),
        }
    }
}

const LONGEST_LOAD: Duration = Duration::from_secs(5);
/// Moments whose drawings are kept.
const MOST_KEPT: usize = 1024;

/// What a script draws at one moment.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawn {
    pub nodes: Vec<Node>,
    /// The parts with an id, on screen or not.
    pub elements: Vec<Element>,
}

/// A loaded graphic. It stays as it was loaded: a change of the file, the props or the size needs a
/// new one.
pub struct Script {
    graphic: Graphic,
    around: Surroundings,
    resolver: SharedResolver,
    patience: Patience,
    /// Before the sandbox, which has to outlive them.
    render: Persistent<Function<'static>>,
    info: Persistent<Object<'static>>,
    sandbox: Sandbox,
    clock: Clock,
    kept: HashMap<u64, Arc<DrawList>>,
    last: Option<(Vec<Node>, Arc<DrawList>)>,
    edits: Edits,
}

impl Script {
    pub fn load(
        graphic: Graphic,
        around: Surroundings,
        resolver: SharedResolver,
        patience: Patience,
    ) -> Result<Self, ScriptError> {
        let refuse = |message: String| ScriptError {
            file: graphic.file.clone(),
            seconds: None,
            message,
        };
        let source = around.folder.script(&graphic.file).map_err(refuse)?;
        let sandbox = Sandbox::new(&around.folder).map_err(|error| refuse(error.to_string()))?;
        let clock = Clock::default();
        let begin = |ctx: &Ctx| start(ctx, &graphic, &source, (&resolver, &clock));
        let loaded = sandbox.within(LONGEST_LOAD, begin);
        let (render, info) = loaded.map_err(refuse)?;
        Ok(Self {
            graphic,
            around,
            resolver,
            patience,
            render,
            info,
            sandbox,
            clock,
            kept: HashMap::new(),
            last: None,
            edits: Edits::new(),
        })
    }

    pub fn graphic(&self) -> &Graphic {
        &self.graphic
    }

    /// What it is drawn with: its own `props` and over them those of the item.
    pub fn props(&self) -> serde_json::Map<String, serde_json::Value> {
        let read = |ctx: &Ctx| -> Result<String, String> {
            let read = || -> rquickjs::Result<Option<rquickjs::String>> {
                let props: Value = self.info.clone().restore(ctx)?.get("props")?;
                ctx.json_stringify(props)
            };
            let json = read().catch(ctx).map_err(explained)?;
            let json = json.map(|json| json.to_string());
            json.unwrap_or(Ok("{}".to_owned()))
                .map_err(|it| it.to_string())
        };
        let json = self.sandbox.within(self.patience.most(), read);
        let props = json.ok().and_then(|json| serde_json::from_str(&json).ok());
        props.unwrap_or_default()
    }

    /// The nodes at a moment, in seconds from the graphic's start.
    pub fn evaluate(&self, seconds: f64) -> Result<Drawn, ScriptError> {
        let run = |ctx: &Ctx| self.run(ctx, seconds);
        self.sandbox
            .within(self.patience.most(), run)
            .map_err(|message| self.refusal(seconds, message))
    }

    /// The changes that the item makes to its elements, from now on part of what is drawn.
    pub fn change_elements(&mut self, edits: Edits) {
        if self.edits != edits {
            self.edits = edits;
            self.kept.clear();
        }
    }

    /// The nodes at a moment with the changes of the item.
    pub fn nodes(&self, seconds: f64) -> Result<Vec<Node>, ScriptError> {
        let draw = |seconds: f64| Ok(self.evaluate(seconds)?.nodes);
        if self.edits.is_empty() {
            return draw(seconds);
        }
        edited(&self.edits, seconds, self.graphic.fps, &draw)
    }

    /// What to draw at a moment. The same nodes give the same list, which costs nothing to draw
    /// again.
    pub fn draw(&mut self, seconds: f64) -> Result<Arc<DrawList>, ScriptError> {
        if let Some(list) = self.kept.get(&seconds.to_bits()) {
            return Ok(Arc::clone(list));
        }
        let nodes = self.nodes(seconds)?;
        let list = match self.last.take() {
            Some((last, list)) if last == nodes => list,
            _ => self
                .resolver
                .borrow_mut()
                .resolve(&nodes, (self.graphic.width, self.graphic.height))
                .map_err(|error| self.refusal(seconds, error.to_string()))?,
        };
        if self.kept.len() >= MOST_KEPT {
            self.kept.clear();
        }
        self.kept.insert(seconds.to_bits(), Arc::clone(&list));
        self.last = Some((nodes, Arc::clone(&list)));
        Ok(list)
    }

    /// Where its named nodes are at a moment, with the changes of the item.
    pub fn boxes(&self, seconds: f64) -> Result<Vec<NodeBox>, ScriptError> {
        let nodes = self.nodes(seconds)?;
        let canvas = (self.graphic.width, self.graphic.height);
        let boxes = self.resolver.borrow_mut().boxes(&nodes, canvas);
        boxes.map_err(|error| self.refusal(seconds, error.to_string()))
    }

    pub(crate) fn refusal(&self, seconds: f64, message: String) -> ScriptError {
        ScriptError {
            file: self.graphic.file.clone(),
            seconds: Some(seconds),
            message,
        }
    }

    fn run(&self, ctx: &Ctx, seconds: f64) -> Result<Drawn, String> {
        self.clock.set(seconds);
        let frame = libm::floor(seconds * self.graphic.fps + 1e-6);
        let call = || -> rquickjs::Result<Value> {
            let render = self.render.clone().restore(ctx)?;
            let info = self.info.clone().restore(ctx)?;
            info.set("frame", frame)?;
            render.call((seconds, info))
        };
        let made = call().catch(ctx).map_err(explained)?;
        if made.is_promise() {
            return Err("render is async: it has to return nodes at once".to_owned());
        }
        let mut resolver = self.resolver.borrow_mut();
        let moment = (seconds, self.graphic.duration);
        let mut decoder = Decoder::new(ctx, &self.around, &mut resolver, moment)
            .map_err(|error| error.to_string())?;
        let nodes = decoder.nodes(&made).map_err(|fault| {
            if fault.is_thrown {
                explained(CaughtError::from_error(ctx, Error::Exception))
            } else {
                fault.to_string()
            }
        })?;
        Ok(Drawn {
            nodes,
            elements: decoder.elements,
        })
    }
}

type Loaded = (Persistent<Function<'static>>, Persistent<Object<'static>>);

fn start(
    ctx: &Ctx,
    graphic: &Graphic,
    source: &str,
    (resolver, clock): (&SharedResolver, &Clock),
) -> Result<Loaded, String> {
    let evaluate = || -> rquickjs::Result<Object> {
        host::install(ctx, resolver, clock)?;
        prepare(ctx)?;
        let module = Module::declare(ctx.clone(), graphic.file.as_str(), source)?;
        let (module, done) = module.eval()?;
        done.finish::<()>()?;
        module.namespace()
    };
    let exports = evaluate().catch(ctx).map_err(explained)?;
    let render: Value = exports.get("default").map_err(|error| error.to_string())?;
    let render = render.into_function().ok_or(
        "has no render function: export default function render(t, { width, height, props }) { … }",
    )?;
    let info = || -> rquickjs::Result<Object> {
        let own: Value = exports.get("props")?;
        info_of(ctx, graphic, own.as_object())
    };
    let info = info().catch(ctx).map_err(explained)?;
    Ok((Persistent::save(ctx, render), Persistent::save(ctx, info)))
}

/// Everything but `frame`, which changes. The props are frozen, so that a script can't change them
/// from one moment to the next.
fn info_of<'js>(
    ctx: &Ctx<'js>,
    graphic: &Graphic,
    own: Option<&Object<'js>>,
) -> rquickjs::Result<Object<'js>> {
    const FREEZE: &str = "(function freeze(value) {
        if (typeof value === 'object' && value !== null && !Object.isFrozen(value)) {
            Object.freeze(value);
            Object.values(value).forEach(freeze);
        }
        return value;
    })";
    let props = Object::new(ctx.clone())?;
    let given = ctx.json_parse(graphic.props.as_str())?;
    for source in [own, given.as_object()].into_iter().flatten() {
        for entry in source.props::<String, Value>() {
            let (name, value) = entry?;
            props.set(name, value)?;
        }
    }
    let freeze: Function = ctx.eval(FREEZE)?;
    let (width, height) = (graphic.width, graphic.height);
    let canvas = Object::new(ctx.clone())?;
    canvas.set("width", width)?;
    canvas.set("height", height)?;
    canvas.set("fps", graphic.fps)?;
    let info = Object::new(ctx.clone())?;
    info.set("width", width)?;
    info.set("height", height)?;
    info.set("fps", graphic.fps)?;
    info.set("duration", graphic.duration)?;
    info.set("props", freeze.call::<_, Value>((props,))?)?;
    info.set("canvas", freeze.call::<_, Value>((canvas,))?)?;
    Ok(info)
}
