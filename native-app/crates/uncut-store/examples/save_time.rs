//! How long an edit and its undo take until they are saved, with the parts of the work beside them:
//! `cargo run --release -p uncut-store --example save_time -- <folder with a project.json>`

use std::fs;
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde_json::json;
use uncut_model::patch::Patch;
use uncut_model::{JsonField, Modules, Project, file_text};
use uncut_store::session::Edit;
use uncut_store::{EditingSession, Projects, Recents, write_atomic};

const ROUNDS: usize = 40;
const PAUSE: Duration = Duration::from_millis(50);

fn times(name: &str, mut work: impl FnMut()) {
    let mut times: Vec<f64> = (0..ROUNDS).map(|_| timed(&mut work)).collect();
    say(name, &mut times);
}

fn timed(work: &mut impl FnMut()) -> f64 {
    sleep(PAUSE);
    let started = Instant::now();
    work();
    started.elapsed().as_secs_f64() * 1000.0
}

fn say(name: &str, times: &mut [f64]) {
    times.sort_by(f64::total_cmp);
    let (least, middle, most) = (times[0], times[times.len() / 2], times[times.len() - 1]);
    println!("{name:<32} median {middle:6.2} ms, {least:6.2} to {most:6.2}");
}

fn edits_and_undos(session: &mut EditingSession) {
    let split = json!([{ "op": "split_item", "item": "cut-500", "at": 7, "newId": "half" }]);
    let (mut edits, mut undos) = (Vec::new(), Vec::new());
    for _ in 0..ROUNDS {
        edits.push(timed(&mut || {
            session.edit(&Edit::new(split.clone())).expect("a split");
        }));
        undos.push(timed(&mut || {
            session.undo().expect("an undo");
        }));
    }
    say("edit, saved", &mut edits);
    say("undo, saved", &mut undos);
}

fn parts(folder: &Path, project: &Arc<Project>) {
    let state = project.to_value();
    let text = file_text(&state);
    println!("{} KB", text.len() / 1000);
    let copy = folder.join("copy.json");
    times("replace a file", || {
        write_atomic(&copy, &text).expect("a written file");
    });
    times("read it and compare", || {
        assert!(fs::read_to_string(&copy).expect("a text") == text);
    });
    times("project to JSON", || drop(black_box(project.to_value())));
    times("JSON to text", || drop(black_box(file_text(&state))));
    times("patch", || drop(black_box(Patch::between(&state, &state))));
    times("JSON copied", || drop(black_box(state.clone())));
    times("JSON to project", || {
        drop(black_box(Project::from_value(state.clone())));
    });
}

fn main() {
    let source = PathBuf::from(std::env::args().nth(1).expect("a project folder"));
    let home = tempfile::tempdir().expect("a folder");
    let folder = home.path().join("Copy.uncut");
    fs::create_dir(&folder).expect("a folder");
    fs::copy(source.join("project.json"), folder.join("project.json")).expect("a project");
    let modules = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../spec/modules/builtin");
    let modules = Modules::load(Path::new(modules)).expect("the built-in modules");
    let projects = Projects::new(Arc::new(modules), Recents::in_folder(home.path()));
    let open = projects.open(&folder).expect("a project");
    let mut session = EditingSession::new(open);
    edits_and_undos(&mut session);
    parts(&folder, session.project());
}
