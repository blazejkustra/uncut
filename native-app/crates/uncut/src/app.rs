use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use clap::Parser;
use uncut_ui::Options;

use uncut_ui::host::Outside;
use uncut_ui::routing::Wishes;
use uncut_ui::setup::Setup;
use uncut_ui::updates::StartUpdates;

use crate::host::MacHost;
use crate::keeper::{KeptFile, data_folder};
use crate::mock::{self, Condition, Fault, Scene, Start};
use crate::real;

/// Edits video projects. For tests of the interface alone it works with drawn projects of its own
/// that stay in memory: any of `--sample`, `--chat`, `--fault` and `--setup` asks for those.
#[derive(Parser)]
#[command(version)]
struct Arguments {
    /// The folder of a project to open.
    project: Option<PathBuf>,
    /// Where the list of recent projects and the preferences are kept.
    #[arg(long)]
    data: Option<PathBuf>,
    /// A driven app plays in silence unless it gets this.
    #[arg(long)]
    sound: bool,
    /// The drawn project to start with: film, large or empty. With "welcome" there are only recent
    /// ones, and with "new" there never was one.
    #[arg(long, value_parser = sample)]
    sample: Option<Start>,
    /// What the chat of the first window holds: talk, permission, question, storyboard, critic,
    /// limit or long.
    #[arg(long, value_parser = scene)]
    chat: Option<Scene>,
    /// What goes wrong: export, import, save, file, open, recents or slow. Several with commas.
    #[arg(long, value_parser = fault, value_delimiter = ',')]
    fault: Vec<Fault>,
    /// What this Mac has for the agents: ready, signed-out, bare or first, for the first start.
    #[arg(long, value_parser = condition)]
    setup: Option<Condition>,
    /// The newer version of Uncut that a drawn app finds.
    #[arg(long)]
    update: Option<String>,
    /// The file with the preferences. A driven app has none of its own.
    #[arg(long)]
    preferences: Option<PathBuf>,
    /// The size of the first window, as 1440x900.
    #[arg(long, value_parser = size)]
    size: Option<(f32, f32)>,
    /// Stays in the background and takes orders on this socket.
    #[cfg(feature = "driver")]
    #[arg(long)]
    driver: Option<PathBuf>,
}

fn sample(name: &str) -> Result<Start, String> {
    Start::named(name).ok_or_else(|| format!("there is no project called {name}"))
}

fn condition(name: &str) -> Result<Condition, String> {
    Condition::named(name).ok_or_else(|| format!("no Mac is called {name}"))
}

fn scene(name: &str) -> Result<Scene, String> {
    Scene::named(name).ok_or_else(|| format!("there is no chat called {name}"))
}

fn fault(name: &str) -> Result<Fault, String> {
    Fault::named(name).ok_or_else(|| format!("there is no fault called {name}"))
}

fn size(text: &str) -> Result<(f32, f32), String> {
    let sides = text
        .split_once('x')
        .ok_or("two numbers with an x between")?;
    let side = |text: &str| text.parse::<f32>().map_err(|error| error.to_string());
    Ok((side(sides.0)?, side(sides.1)?))
}

const WELCOME: (f32, f32) = (1000.0, 720.0);
const EDITOR: (f32, f32) = (1440.0, 900.0);

impl Arguments {
    fn is_drawn(&self) -> bool {
        self.sample.is_some()
            || self.chat.is_some()
            || !self.fault.is_empty()
            || self.setup.is_some()
    }

    fn is_driven(&self) -> bool {
        #[cfg(feature = "driver")]
        return self.driver.is_some();
        #[cfg(not(feature = "driver"))]
        false
    }

    fn window(&self) -> (f32, f32) {
        let sample = self.sample.unwrap_or_default();
        let is_editor = self.project.is_some() || !matches!(sample, Start::Welcome | Start::New);
        self.size
            .unwrap_or(if is_editor { EDITOR } else { WELCOME })
    }

    fn remembers_sizes(&self) -> bool {
        self.size.is_none() && (!self.is_driven() || self.preferences.is_some())
    }

    fn keeper(&self) -> KeptFile {
        match (&self.preferences, &self.data) {
            (Some(path), _) => KeptFile::at(path.clone()),
            (None, Some(folder)) => KeptFile::at(folder.join("ui.json")),
            (None, None) if self.is_driven() => KeptFile::nowhere(),
            (None, None) => KeptFile::at(data_folder().join("ui.json")),
        }
    }
}

/// What the windows are made with, and what ends when the app does.
struct World {
    connect: Rc<dyn Fn() -> Outside>,
    setup: Arc<dyn Setup>,
    updates: StartUpdates,
    quit: Rc<dyn Fn()>,
    /// Gets the way to ask the windows to open something.
    wishes: Box<dyn FnOnce(Wishes)>,
}

fn drawn(arguments: &Arguments) -> World {
    let start = Cell::new(arguments.sample.unwrap_or_default());
    let scene = Cell::new(arguments.chat.unwrap_or_default());
    let faults = arguments.fault.clone();
    let connect =
        move || mock::connect(start.replace(Start::Welcome), scene.take(), faults.clone());
    World {
        connect: Rc::new(connect),
        setup: Arc::new(mock::Mac::new(arguments.setup.unwrap_or_default())),
        updates: mock::updates(arguments.update.clone()),
        quit: Rc::new(|| ()),
        wishes: Box::new(|_| ()),
    }
}

fn real(arguments: &Arguments) -> World {
    let data = arguments.data.clone().unwrap_or_else(data_folder);
    let is_muted = arguments.is_driven() && !arguments.sound;
    let windows = Arc::new(real::Windows::new(data, is_muted, arguments.is_driven()));
    let mac = real::Mac::new(windows.clone()).unwrap_or_else(|error| {
        eprintln!("Uncut can't look at this Mac: {error}");
        std::process::exit(1)
    });
    let (quit, wished) = (windows.clone(), windows.clone());
    let connect = move || {
        windows.connect().unwrap_or_else(|error| {
            eprintln!("Uncut can't start its service: {error}");
            std::process::exit(1)
        })
    };
    World {
        connect: Rc::new(connect),
        setup: Arc::new(mac),
        updates: real::updates::start(arguments.is_driven()),
        quit: Rc::new(move || quit.end()),
        wishes: Box::new(move |wishes| wished.take_wishes(wishes)),
    }
}

fn whole(path: &Path) -> String {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    path.display().to_string()
}

/// The driver knows when the answers are there.
#[cfg(feature = "driver")]
fn watched(mut outside: Outside) -> Outside {
    outside.client = Arc::new(uncut_ui::driver::Watched(outside.client));
    outside
}

#[cfg(not(feature = "driver"))]
fn watched(outside: Outside) -> Outside {
    outside
}

pub fn main() {
    let arguments = Arguments::parse();
    let world = match arguments.is_drawn() {
        true => drawn(&arguments),
        false => real(&arguments),
    };
    let (is_driven, connect) = (arguments.is_driven(), world.connect);
    let connect = move || {
        if is_driven {
            uncut_mac::window::stay_in_background();
            return watched(connect());
        }
        connect()
    };
    uncut_mac::window::draw_text_as_designed();
    uncut_ui::run(Options {
        host: Rc::new(MacHost::new(is_driven)),
        setup: world.setup,
        keeper: Arc::new(arguments.keeper()),
        updates: world.updates,
        first_check: real::updates::first_check(),
        connect: Rc::new(connect),
        quit: world.quit,
        wishes: world.wishes,
        project: arguments.project.as_deref().map(whole),
        size: arguments.window(),
        remembers_sizes: arguments.remembers_sizes(),
        #[cfg(feature = "driver")]
        driver: arguments.driver,
    });
}
