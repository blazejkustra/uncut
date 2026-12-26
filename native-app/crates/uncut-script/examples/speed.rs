//! How long a graphic takes per moment: `speed <file.js> [seconds]`.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

use uncut_scene::{Fonts, Resolver};
use uncut_script::{Folder, Graphic, Patience, Script, Surroundings};

const FPS: f64 = 60.0;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let file = PathBuf::from(args.next().ok_or("which file?")?);
    let duration: f64 = args.next().map_or(Ok(6.0), |text| text.parse())?;
    let graphic = Graphic {
        file: file.file_name().ok_or("a file")?.to_string_lossy().into(),
        width: 1920,
        height: 1080,
        fps: FPS,
        duration,
        props: "{}".to_owned(),
    };
    let around = Surroundings {
        folder: Folder::new(file.parent().ok_or("a folder")?.to_owned()),
        media: Rc::new(BTreeSet::from(["m-demo".to_owned()])),
        components: None,
    };
    let resolver = Rc::new(RefCell::new(Resolver::new(Fonts::load(&[]))));
    let started = Instant::now();
    let mut script = Script::load(graphic, around, Rc::clone(&resolver), Patience::Export)?;
    println!("load {:.2} ms", started.elapsed().as_secs_f64() * 1000.0);
    let frames = (duration * FPS) as u32;
    let mut evaluated = Vec::new();
    let mut drawn = Vec::new();
    for frame in 0..frames {
        let seconds = f64::from(frame) / FPS;
        let started = Instant::now();
        script.evaluate(seconds)?;
        evaluated.push(started.elapsed().as_secs_f64() * 1000.0);
        let started = Instant::now();
        script.draw(seconds)?;
        drawn.push(started.elapsed().as_secs_f64() * 1000.0);
    }
    for (name, mut times) in [("nodes", evaluated), ("nodes and list", drawn)] {
        times.sort_by(f64::total_cmp);
        let at = |share: f64| times[((times.len() - 1) as f64 * share) as usize];
        println!(
            "{name}: median {:.2} ms, p99 {:.2} ms, most {:.2} ms",
            at(0.5),
            at(0.99),
            at(1.0)
        );
    }
    Ok(())
}
