//! How long looking at footage takes: `look_load <video> <person|subject|faces|lead> <seconds>
//! <folder>`. What is seen is kept in the folder. It prints the seconds the work took.
#![cfg(target_os = "macos")]

use std::error::Error;
use std::path::Path;
use std::time::Instant;

use uncut_analysis::vision::{SeenFiles, need_called};
use uncut_core::vision::STEP_SECONDS;
use uncut_mac::vision::{find_faces, find_leads, make_mattes};
use uncut_media::tools::Tools;

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [video, needs, seconds, folder] = arguments.as_slice() else {
        return Err("look_load <video> <person|subject|faces|lead> <seconds> <folder>".into());
    };
    let path = Path::new(video);
    let files = SeenFiles {
        project: folder.into(),
        media: "m".into(),
        key: uncut_media::file_key(path)?,
    };
    let steps = 0..(seconds.parse::<f64>()? / STEP_SECONDS).ceil() as u32;
    let tools = Tools::from_environment();
    let since = Instant::now();
    let tell = &mut |_| {};
    match need_called(needs) {
        _ if needs == "lead" => find_leads(&tools, &files, path, steps, tell)?,
        Some(uncut_core::vision::Need::Faces) => find_faces(&tools, &files, path, steps, tell)?,
        Some(needs) => make_mattes(&tools, &files, path, needs, steps, tell)?,
        None => return Err("nobody knows what that is".into()),
    }
    println!("{:.1}", since.elapsed().as_secs_f64());
    Ok(())
}
