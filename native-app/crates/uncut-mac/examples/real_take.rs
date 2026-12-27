//! Records a window of this Mac for a few seconds, only when macOS allows it already.
//! `real_take <words in the window's app or title> <seconds> <folder>`

use std::path::PathBuf;
use std::thread::sleep;
use std::time::Duration;

use uncut_media::capture::{Access, Input, Right, SourceKind, TakePlan};

fn main() {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let recorder = uncut_mac::capture::recorder();
    for right in [Right::Screen, Right::Camera, Right::Microphone] {
        println!("{right:?}: {:?}", recorder.access(right));
    }
    println!("{} cameras", recorder.cameras().len());
    println!("{} microphones", recorder.microphones().len());
    if recorder.access(Right::Screen) != Access::Allowed {
        return;
    }
    let [words, seconds, folder] = &arguments[..] else {
        return;
    };
    let sources = recorder.sources().unwrap();
    let is_wanted = |app: &Option<String>, name: &str| {
        name.contains(words) || app.as_ref().is_some_and(|app| app.contains(words))
    };
    let windows = sources.iter().filter(|it| it.kind == SourceKind::Window);
    let mut wanted = windows.filter(|it| is_wanted(&it.app, &it.name));
    let source = wanted.next().expect("no such window");
    println!("{source:?}");
    let shot = recorder.shot(&source.id, (400, 300)).unwrap();
    println!("shot {}x{}", shot.width, shot.height);
    let folder = PathBuf::from(folder);
    let mut take = recorder
        .prepare(&TakePlan {
            fps: 30.0,
            inputs: vec![
                (Input::Screen(source.id.clone()), folder.join("screen.mp4")),
                (Input::System, folder.join("system.m4a")),
            ],
            left_out: Vec::new(),
        })
        .unwrap();
    take.begin();
    sleep(Duration::from_secs_f64(seconds.parse().unwrap()));
    println!("{:?}, {:?}", take.problem(), take.seconds());
    println!("{:?}", take.finish());
}
