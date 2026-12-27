//! Indexes the projects of a folder and searches in them, for `judge/ts/footage-check.ts`:
//! `footage <recents.json> <queries.json> <index>`. Prints one JSON line and waits for the end of
//! its input, so that somebody can see what it costs while it does nothing.

use std::error::Error;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use std::{env, fs};

use serde_json::{Value, json};
use uncut_analysis::footage::{
    Asked, Hit, Indexer, ProjectFootage, Source, Status, Store, Surroundings,
};

const HITS: usize = 30;

type Recent = (PathBuf, String);

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<_> = env::args().skip(1).collect();
    let [recents, queries, index] = arguments.as_slice() else {
        return Err("footage <recents.json> <queries.json> <index>".into());
    };
    let recents: Vec<Recent> = list(recents)?.iter().map(recent).collect();
    let (folder, name) = recents.first().ok_or("no project")?.clone();

    let start = Instant::now();
    let indexer = Indexer::start(Store::open(Path::new(index)), surroundings(recents))?;
    indexer.settle();
    indexer.project_changed(ProjectFootage::read(&folder, &name));
    indexer.settle();
    let build = since(start);
    let indexed = indexer.status().counts.everywhere;

    let start = Instant::now();
    indexer.project_changed(None);
    indexer.settle();
    let look_again = since(start);
    indexer.project_changed(ProjectFootage::read(&folder, &name));
    indexer.settle();

    let mut searches = Vec::new();
    let mut found = Vec::new();
    for query in list(queries)? {
        let words = query["query"].as_str().unwrap_or_default();
        let start = Instant::now();
        let hits = indexer.search(words, query["thisProject"] == true, HITS)?;
        searches.push(since(start));
        found.push(hits.iter().map(shown).collect::<Vec<_>>());
    }
    let told = json!({
        "build": build,
        "lookAgain": look_again,
        "indexed": indexed,
        "searches": searches,
        "found": found,
    });
    println!("{told}");
    io::stdin().read_to_end(&mut Vec::new())?;
    Ok(())
}

fn list(file: &str) -> Result<Vec<Value>, Box<dyn Error>> {
    Ok(serde_json::from_str(&fs::read_to_string(file)?)?)
}

fn recent(value: &Value) -> Recent {
    let text = |key: &str| value[key].as_str().unwrap_or_default().to_owned();
    (text("dir").into(), text("name"))
}

fn surroundings(recents: Vec<Recent>) -> Surroundings {
    Surroundings {
        recent_projects: Box::new(move || recents.clone()),
        request: Box::new(|_| Asked {
            job: None,
            outcome: Box::new(|| None),
        }),
        cancel_job: Box::new(|_| ()),
        on_status: Box::new(|_: Status| ()),
        pictures: env::temp_dir().join("no-such-pictures"),
        scan_delay: Duration::ZERO,
    }
}

fn shown(hit: &Hit) -> Value {
    let Hit {
        moment,
        place,
        is_here,
    } = hit;
    let mut shown = json!({
        "id": moment.id,
        "fingerprint": moment.fingerprint,
        "source": if moment.source == Source::Speech { "speech" } else { "visual" },
        "start": moment.start,
        "end": moment.end,
        "before": moment.before,
        "match": moment.matched,
        "after": moment.after,
        "path": place.path,
        "name": place.name,
        "project": { "dir": place.project_folder, "name": place.project_name },
    });
    if *is_here {
        shown["media"] = json!(place.media);
    }
    shown
}

fn since(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}
