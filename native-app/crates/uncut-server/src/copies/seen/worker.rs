//! The process that looks at footage with Apple's Vision. A fault inside Vision ends only this one.

use std::io::{self, Write};
use std::process::ExitCode;
use std::{env, process, thread};

use rustix::process::{Pid, getppid};
use uncut_analysis::vision::{SeenFiles, need_called};
use uncut_core::plan::Mark;
use uncut_mac::vision::{
    are_people_in, find_faces, find_leads, find_people, follow_object, make_mattes,
};
use uncut_media::MediaError;
use uncut_media::tools::Tools;

use super::order::{ARGUMENT, Order, Task, Told, TrackLine, area_of, sides};

/// Does the work when this process was started for it, and gives its exit code.
pub(crate) fn run_as_vision_worker() -> Option<ExitCode> {
    let mut arguments = env::args_os().skip(1);
    if arguments.next()? != ARGUMENT {
        return None;
    }
    let order = arguments.next().and_then(|order| order.into_string().ok());
    let Some(order) = order.and_then(|order| serde_json::from_str(&order).ok()) else {
        eprintln!(
            "[uncut] {ARGUMENT} is for Uncut itself: it looks at what another Uncut asks for"
        );
        return Some(ExitCode::FAILURE);
    };
    // The Mac's readers don't like to be waited for on the first thread.
    let looking = thread::spawn(move || look(&order));
    let broken = |_| {
        Err(MediaError::Decoder(
            "it stopped after an error of its own".into(),
        ))
    };
    match looking.join().unwrap_or_else(broken) {
        Ok(()) => Some(ExitCode::SUCCESS),
        Err(error) => {
            tell(&Told::Failed(error.to_string()));
            Some(ExitCode::FAILURE)
        }
    }
}

fn look(order: &Order) -> Result<(), MediaError> {
    let tools = Tools::from_environment();
    let parent = getppid();
    let mut on_seconds = |seconds: f64| {
        end_without(parent);
        tell(&Told::At(seconds));
    };
    let files = SeenFiles {
        project: order.project.clone(),
        media: order.media.clone(),
        key: order.key.clone(),
    };
    let path = &order.path;
    match &order.task {
        Task::Mattes { needs, steps } => {
            let needs = need_called(needs);
            let needs = needs.ok_or_else(|| MediaError::unsupported("nobody knows that matte"))?;
            make_mattes(&tools, &files, path, needs, steps.clone(), &mut on_seconds)
        }
        Task::Faces { steps } => find_faces(&tools, &files, path, steps.clone(), &mut on_seconds),
        Task::Lead { steps } => find_leads(&tools, &files, path, steps.clone(), &mut on_seconds),
        Task::Everybody { steps } => {
            find_people(&tools, &files, path, steps.clone(), &mut on_seconds)
        }
        Task::People { seconds } => {
            let found = are_people_in(&tools, path, seconds, &mut on_seconds)?;
            tell(&Told::People(found));
            Ok(())
        }
        Task::Track { start, end, area } => {
            let mark = Mark {
                start: *start,
                end: *end,
                area: area_of(*area),
            };
            let frames = follow_object(&tools, path, &mark, &mut on_seconds)?.into_iter();
            let lines = frames.map(|frame| -> TrackLine { (frame.seconds, frame.area.map(sides)) });
            tell(&Told::Tracked(lines.collect()));
            Ok(())
        }
    }
}

fn tell(told: &Told) {
    if let Ok(line) = serde_json::to_string(told) {
        let _ = writeln!(io::stdout(), "{line}");
    }
}

/// Nobody wants the answer once the program that asked for it is gone.
fn end_without(parent: Option<Pid>) {
    if getppid() != parent {
        process::exit(1);
    }
}
