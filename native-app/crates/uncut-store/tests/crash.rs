mod common;

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use common::{Editor, Place};
use rusqlite::Connection;
use rustix::process::{Pid, Signal, kill_process};
use uncut_store::Loaded;
use uncut_store::history::RowKind;

const SAVES: usize = 200;
const ROUNDS: usize = 20;
/// With `SAVES` in each, the history keeps every row.
const ROUNDS_OF_A_PROJECT: usize = 5;
const FOLDER: &str = "UNCUT_CRASH_FOLDER";
const DATA: &str = "UNCUT_CRASH_DATA";

/// The process that `nothing_reported_saved_is_lost` kills. Says each revision once it is saved.
#[test]
#[ignore = "runs as a child of the crash test"]
fn child_that_saves() {
    let folder = std::env::var(FOLDER).unwrap();
    let data = std::env::var(DATA).unwrap();
    let open = common::projects(Path::new(&data))
        .open(Path::new(&folder))
        .unwrap();
    let mut editor = Editor(open);
    let mut output = std::io::stdout();
    writeln!(output, "\nopen {}", editor.0.revision()).unwrap();
    for _ in 0..SAVES {
        if editor.0.revision() % 7 == 6 && !editor.0.cursor().past.is_empty() {
            editor.undo();
        } else {
            editor.add_title(&format!("t{}", editor.0.revision() + 1));
        }
        writeln!(output, "saved {}", editor.0.revision()).unwrap();
    }
}

/// A child process, and the last revision it reported.
struct Child {
    process: std::process::Child,
    last: Arc<AtomicI64>,
    reader: thread::JoinHandle<()>,
}

impl Child {
    /// Returns when it has opened the project.
    fn start(place: &Place) -> Self {
        let mut process = Command::new(std::env::current_exe().unwrap())
            .args(["child_that_saves", "--exact", "--ignored", "--nocapture"])
            .env(FOLDER, place.folder("Crash"))
            .env(DATA, place.path().join("data"))
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let output = BufReader::new(process.stdout.take().unwrap());
        let last = Arc::new(AtomicI64::new(-1));
        let (opened, is_open) = std::sync::mpsc::channel();
        let seen = Arc::clone(&last);
        let reader = thread::spawn(move || {
            for line in output.lines().map_while(Result::ok) {
                if let Some(revision) = line.strip_prefix("open ") {
                    seen.store(revision.parse().unwrap(), Ordering::SeqCst);
                    opened.send(()).unwrap();
                }
                if let Some(revision) = line.strip_prefix("saved ") {
                    seen.store(revision.parse().unwrap(), Ordering::SeqCst);
                }
            }
        });
        is_open.recv().unwrap();
        Self {
            process,
            last,
            reader,
        }
    }

    /// Stops it where it is. It runs no line more.
    fn freeze(&self) {
        let pid = Pid::from_child(&self.process);
        kill_process(pid, Signal::STOP).unwrap();
    }

    /// `kill -9`. Gives the last revision it reported.
    fn kill(mut self) -> i64 {
        self.process.kill().unwrap();
        self.process.wait().unwrap();
        self.reader.join().unwrap();
        self.last.load(Ordering::SeqCst)
    }
}

/// Opens the project and checks that its history is whole: a row for every revision, and the newest
/// one brings `project.json`.
fn open_whole(place: &Place, round: &str) -> Editor {
    let mut editor = place.open("Crash");
    let found = editor.0.revision();
    assert_eq!(editor.0.history().problem(), None, "{round}");
    assert_eq!(editor.0.loaded(), &Loaded::Unchanged, "{round}");
    let rows: Vec<_> = editor.0.history().rows().map(|row| row.revision).collect();
    assert_eq!(rows, (0..=found).collect::<Vec<_>>(), "{round}");
    let titles = editor.titles().len();
    assert_eq!(expected_titles(&mut editor, found), titles, "{round}");
    assert!(!pending_file(place).exists(), "{round}");
    editor
}

fn pending_file(place: &Place) -> PathBuf {
    place.folder("Crash").join(".cache/pending-revision.json")
}

fn random_part_of(longest: Duration, round: usize) -> Duration {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let mixed = (now.subsec_nanos() as u64 + round as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    longest.mul_f64((mixed >> 40) as f64 / (1u64 << 24) as f64)
}

fn expected_titles(editor: &mut Editor, revision: i64) -> usize {
    editor.0.restore(revision).unwrap().project.tracks[0]
        .items
        .len()
}

/// Kills a child at a random moment and opens what it left. True when that was ahead of what the
/// child had reported.
fn kill_and_open(place: &Place, round: usize) -> bool {
    let delay = random_part_of(Duration::from_millis(1500), round);
    let child = Child::start(place);
    thread::sleep(delay);
    let reported = child.kill();
    let found = open_whole(place, &format!("round {round}")).0.revision();
    assert!(
        found == reported || found == reported + 1,
        "round {round}: {reported} was reported, {found} is on disk"
    );
    println!("round {round}: killed after {delay:?}, {reported} reported, {found} found");
    found > reported
}

fn kills_of_a_project(first: usize) -> usize {
    let place = Place::new();
    drop(place.create("Crash"));
    let rounds = first..first + ROUNDS_OF_A_PROJECT;
    rounds.filter(|round| kill_and_open(&place, *round)).count()
}

#[test]
fn nothing_reported_saved_is_lost() {
    let ahead: usize = thread::scope(|scope| {
        let projects: Vec<_> = (0..ROUNDS)
            .step_by(ROUNDS_OF_A_PROJECT)
            .map(|first| scope.spawn(move || kills_of_a_project(first)))
            .collect();
        projects.into_iter().map(|it| it.join().unwrap()).sum()
    });
    println!("{ahead} rounds kept a save that wasn't reported yet");
}

/// Kills the child between `project.json` and the row: the history is locked by this process, so the
/// child waits there. Gives the newest revision the history has.
fn kill_before_the_row(place: &Place, round: usize) -> i64 {
    let child = Child::start(place);
    thread::sleep(random_part_of(Duration::from_millis(200), round));
    let history = Connection::open(place.history("Crash")).unwrap();
    history.busy_timeout(Duration::from_secs(10)).unwrap();
    history.execute_batch("BEGIN IMMEDIATE").unwrap();
    thread::sleep(Duration::from_millis(200));
    assert!(pending_file(place).exists(), "the child isn't saving");
    child.kill();
    head_of(&history)
}

#[test]
fn a_crash_before_the_row_loses_no_row() {
    let place = Place::new();
    drop(place.create("Crash"));
    let mut kinds = Vec::new();
    for round in 0..ROUNDS {
        let recorded = kill_before_the_row(&place, round);
        let mut editor = open_whole(&place, &format!("round {round}"));
        assert_eq!(editor.0.revision(), recorded + 1, "round {round}");
        let row = editor.0.history().row(recorded + 1).unwrap().clone();
        let titles = editor.titles().len();
        if row.kind == RowKind::Edit {
            let edit = editor.0.log().last().unwrap();
            assert_eq!((edit.revision, edit.ops.len()), (recorded + 1, 1));
            editor.undo();
            assert_eq!(editor.titles().len(), titles - 1, "round {round}");
        } else {
            editor.redo();
            assert_eq!(editor.titles().len(), titles + 1, "round {round}");
        }
        println!(
            "round {round}: \"{}\" of revision {} came back",
            row.label, row.revision
        );
        kinds.push(row.kind);
    }
    assert!(kinds.contains(&RowKind::Edit));
}

fn head_of(history: &Connection) -> i64 {
    let sql = "SELECT value FROM meta WHERE key = 'head'";
    let head: String = history.query_row(sql, [], |row| row.get(0)).unwrap();
    head.parse().unwrap()
}

#[test]
fn a_change_from_outside_after_a_crash_is_not_taken_for_the_edit() {
    let place = Place::new();
    drop(place.create("Crash"));
    let recorded = kill_before_the_row(&place, 0);
    let file = place.folder("Crash").join("project.json");
    let text = fs::read_to_string(&file).unwrap();
    fs::write(&file, text.replace("\"Crash\"", "\"By hand\"")).unwrap();
    let editor = place.open("Crash");
    assert!(matches!(editor.0.loaded(), Loaded::Changed(_)));
    let newest = editor.0.history().rows().next_back().unwrap();
    assert_eq!(
        (newest.revision, newest.kind),
        (recorded + 1, RowKind::External)
    );
    assert!(!pending_file(&place).exists());
}

/// The child is stopped as soon as its row waits, which is before it replaces `project.json`.
#[test]
fn a_crash_before_the_project_leaves_no_row() {
    let place = Place::new();
    drop(place.create("Crash"));
    let file = place.folder("Crash").join("project.json");
    let mut stopped_between = 0;
    for round in 0..ROUNDS {
        let child = Child::start(&place);
        thread::sleep(random_part_of(Duration::from_millis(200), round));
        let before = loop {
            let before = fs::read(&file).unwrap();
            if !pending_file(&place).exists() {
                while !pending_file(&place).exists() {}
                break before;
            }
        };
        child.freeze();
        let is_between = pending_file(&place).exists() && fs::read(&file).unwrap() == before;
        let reported = child.kill();
        let found = open_whole(&place, &format!("round {round}")).0.revision();
        assert!(found == reported || found == reported + 1);
        if is_between {
            stopped_between += 1;
            assert_eq!(fs::read(&file).unwrap(), before);
            assert_eq!(found, reported, "round {round}");
        }
    }
    println!("{stopped_between} of {ROUNDS} children were killed before project.json");
    assert!(stopped_between * 2 > ROUNDS);
}
