mod common;

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use common::{Editor, Place};
use uncut_store::Loaded;

const SAVES: usize = 200;
const ROUNDS: usize = 20;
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

/// Starts the child, kills it after some time, and gives the last revision it reported.
fn killed_after(place: &Place, delay: Duration) -> i64 {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["child_that_saves", "--exact", "--ignored", "--nocapture"])
        .env(FOLDER, place.folder("Crash"))
        .env(DATA, place.path().join("data"))
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let output = BufReader::new(child.stdout.take().unwrap());
    let last = Arc::new(AtomicI64::new(-1));
    let (opened, is_open) = std::sync::mpsc::channel();
    let reader = {
        let last = Arc::clone(&last);
        thread::spawn(move || {
            for line in output.lines().map_while(Result::ok) {
                if let Some(revision) = line.strip_prefix("open ") {
                    last.store(revision.parse().unwrap(), Ordering::SeqCst);
                    opened.send(()).unwrap();
                }
                if let Some(revision) = line.strip_prefix("saved ") {
                    last.store(revision.parse().unwrap(), Ordering::SeqCst);
                }
            }
        })
    };
    is_open.recv().unwrap();
    thread::sleep(delay);
    child.kill().unwrap();
    child.wait().unwrap();
    reader.join().unwrap();
    last.load(Ordering::SeqCst)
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

#[test]
fn nothing_reported_saved_is_lost() {
    let place = Place::new();
    drop(place.create("Crash"));
    let mut ahead = 0;
    let mut outside = 0;
    for round in 0..ROUNDS {
        let delay = random_part_of(Duration::from_millis(1500), round);
        let reported = killed_after(&place, delay);
        let mut editor = place.open("Crash");
        let found = editor.0.revision();
        assert_eq!(editor.0.history().problem(), None, "round {round}");
        assert!(
            found == reported || found == reported + 1,
            "round {round}: {reported} was reported, {found} is on disk"
        );
        let labels: Vec<_> = editor.0.history().rows().map(|row| row.revision).collect();
        assert_eq!(labels, (0..=found).collect::<Vec<_>>(), "round {round}");
        ahead += i64::from(found > reported);
        outside += i64::from(matches!(editor.0.loaded(), Loaded::Changed(_)));
        let titles = editor.titles().len();
        assert_eq!(expected_titles(&mut editor, found), titles);
        println!("round {round}: killed after {delay:?}, {reported} reported, {found} found");
    }
    println!(
        "{ahead} rounds kept a save that wasn't reported yet, {outside} without its history row"
    );
}
