use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use clap::Parser;
use uncut_ui::Options;

use crate::host::{MacHost, Screen};
use crate::keeper::KeptFile;
use crate::mock::{self, Condition, Fault, Mac, Scene, Start};

/// Until the service layer is connected, the app works with projects of its own that it keeps in
/// memory.
#[derive(Parser)]
#[command(version)]
struct Arguments {
    /// The project to start with: film, large or empty. With "new" there never was a project.
    #[arg(long, value_parser = sample)]
    sample: Option<Start>,
    /// What the chat of the first window holds: talk, permission, question, storyboard, critic,
    /// limit or long.
    #[arg(long, value_parser = scene)]
    chat: Option<Scene>,
    /// What goes wrong: export, import, save, file, open, recents or slow.
    #[arg(long, value_parser = fault)]
    fault: Option<Fault>,
    /// What this Mac has for the agents: ready, signed-out or bare.
    #[arg(long, value_parser = condition)]
    setup: Option<Condition>,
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

pub fn main() {
    let arguments = Arguments::parse();
    let start = arguments.sample.unwrap_or_default();
    let usual = if matches!(start, Start::Welcome | Start::New) {
        WELCOME
    } else {
        EDITOR
    };
    #[cfg(feature = "driver")]
    let is_driven = arguments.driver.is_some();
    #[cfg(not(feature = "driver"))]
    let is_driven = false;
    let start = Cell::new(start);
    let scene = Cell::new(arguments.chat.unwrap_or_default());
    let connect = move || {
        if is_driven {
            uncut_mac::window::stay_in_background();
        }
        mock::connect(start.replace(Start::Welcome), scene.take(), arguments.fault)
    };
    uncut_mac::window::draw_text_as_designed();
    let keeper = match arguments.preferences {
        Some(path) => KeptFile::at(path),
        None if is_driven => KeptFile::nowhere(),
        None => KeptFile::of_this_mac(),
    };
    uncut_ui::run(Options {
        host: Rc::new(MacHost::new(Screen::default())),
        setup: Arc::new(Mac::new(arguments.setup.unwrap_or_default())),
        keeper: Arc::new(keeper),
        connect: Rc::new(connect),
        size: arguments.size.unwrap_or(usual),
        #[cfg(feature = "driver")]
        driver: arguments.driver,
    });
}
