//! `check-plugin FOLDER`: tells the one who makes a plugin what is wrong with it.

use std::cell::RefCell;
use std::path::Path;
use std::process::ExitCode;
use std::rc::Rc;
use std::{env, fs};

use uncut_plugins::{Component, Contributions, check_plugin};
use uncut_render::check_effect_shader;
use uncut_scene::{Fonts, Resolver};
use uncut_script::{Folder, Graphic, Patience, Script, SharedResolver, Surroundings};

use super::reserved;

const ARGUMENT: &str = "check-plugin";
const HELP: &str = "\
check-plugin FOLDER says what is wrong with an Uncut plugin: its manifest, what it adds,
the scripts of its components, the WGSL of its effects and the files it needs. It reads the
folder as Uncut does when the plugin is added, and starts none of its programs.
It ends with 0 when all is well, and with 1 after a line for each problem.";
/// The length of the drawing that a component is tried in, and the moments.
const SECONDS: f64 = 4.0;
const MOMENTS: [f64; 3] = [0.0, 2.0, 3.9];

/// Does the work when this process was started for it, and gives its exit code.
pub fn run_as_plugin_check() -> Option<ExitCode> {
    let mut arguments = env::args_os().skip(1);
    if arguments.next()? != ARGUMENT {
        return None;
    }
    let folder = arguments.next().filter(|it| it != "--help" && it != "-h");
    let Some(folder) = folder else {
        println!("{HELP}");
        return Some(ExitCode::SUCCESS);
    };
    Some(match problems_of(Path::new(&folder)) {
        Ok(id) => {
            println!("{id} has no problems.");
            ExitCode::SUCCESS
        }
        Err(problems) => {
            for problem in problems {
                eprintln!("{problem}");
            }
            ExitCode::FAILURE
        }
    })
}

/// The id of a plugin without problems.
fn problems_of(folder: &Path) -> Result<String, Vec<String>> {
    let modules = crate::modules(None).map_err(|error| vec![error.to_string()])?;
    let (plugin, mut problems) = check_plugin(folder, &reserved(&modules));
    if let Some(plugin) = &plugin {
        problems.extend(wrong_shaders(&plugin.contributions));
        problems.extend(wrong_components(folder, &plugin.contributions.components));
    }
    match plugin {
        Some(plugin) if problems.is_empty() => Ok(plugin.id().to_owned()),
        _ => Err(problems),
    }
}

fn wrong_shaders(adds: &Contributions) -> impl Iterator<Item = String> {
    adds.shaders.iter().filter_map(|shader| {
        let problem = check_effect_shader(&shader.wgsl).err()?;
        Some(format!("Its shader effect {} fails: {problem}.", shader.id))
    })
}

fn wrong_components(folder: &Path, components: &[Component]) -> Vec<String> {
    if components.is_empty() {
        return Vec::new();
    }
    let resolver: SharedResolver = Rc::new(RefCell::new(Resolver::new(Fonts::load(&[]))));
    let wrong = components.iter().filter_map(|component| {
        let problem = draw(folder, component, &resolver).err()?;
        let id = &component.shown.id;
        Some(format!("Its component {id} fails: {problem}"))
    });
    wrong.collect()
}

/// A project gets the script alone, without the files beside it.
fn draw(folder: &Path, component: &Component, resolver: &SharedResolver) -> Result<(), String> {
    let id = &component.shown.id;
    let alone = tempfile::tempdir().map_err(|error| error.to_string())?;
    let file = format!("{id}.js");
    fs::copy(folder.join(&file), alone.path().join(&file)).map_err(|error| error.to_string())?;
    let around = Surroundings {
        folder: Folder::new(alone.path().to_path_buf()),
        media: Rc::default(),
        components: None,
    };
    let graphic = Graphic {
        file,
        width: 1920,
        height: 1080,
        fps: 30.0,
        duration: SECONDS,
        props: component.shown.defaults.to_string(),
    };
    let script = Script::load(graphic, around, Rc::clone(resolver), Patience::Export);
    let mut script = script.map_err(|error| error.to_string())?;
    for moment in MOMENTS {
        script.draw(moment).map_err(|error| error.to_string())?;
    }
    Ok(())
}
