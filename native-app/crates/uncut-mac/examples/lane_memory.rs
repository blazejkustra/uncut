//! What decode lanes cost: `lane_memory <lanes> <on screen> <file>…` plays the files in real time,
//! then rests, parks and closes the lanes, and prints the memory of this process and of the
//! decoder's after each step.
#![cfg(target_os = "macos")]

use std::error::Error;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use uncut_mac::decode::mac_decoders;
use uncut_media::tools::Tools;
use uncut_media::{
    FrameSource, LaneOptions, LanePool, MediaAddress, MediaFile, MediaTime, PoolUse, Taken,
};

const TICK: Duration = Duration::from_micros(16_667);
const PLAYED: Duration = Duration::from_secs(5);
const MEGABYTE: u64 = 1024 * 1024;

type Failure = Box<dyn Error>;

fn main() -> Result<(), Failure> {
    let mut arguments = std::env::args().skip(1);
    let mut count = || -> Result<usize, Failure> {
        Ok(arguments.next().ok_or("lanes, on screen, files")?.parse()?)
    };
    let (lanes, on_screen) = (count()?, count()?);
    let files = arguments.map(open).collect::<Result<Vec<_>, _>>()?;
    let decoders = mac_decoders();
    report("before");
    let lanes = (0..lanes)
        .map(|lane| {
            let options = LaneOptions {
                first: MediaTime::ZERO,
                ahead: if lane < on_screen { 6 } else { 2 },
                size: None,
                wake: None,
            };
            decoders.open(&files[lane % files.len()], options)
        })
        .collect::<Result<Vec<_>, _>>()?;
    play(&lanes, on_screen);
    report("played");
    std::thread::sleep(Duration::from_secs(11));
    report("rested for 11 s");
    for lane in &lanes {
        lane.seek(MediaTime::from_seconds(3.0));
    }
    std::thread::sleep(Duration::from_secs(2));
    report("sought");
    for error in lanes.iter().filter_map(|lane| lane.state().error) {
        println!("a lane failed: {error}");
    }
    for lane in &lanes {
        lane.park();
    }
    std::thread::sleep(Duration::from_secs(1));
    report("parked");
    drop(lanes);
    std::thread::sleep(Duration::from_secs(1));
    report("closed");
    Ok(())
}

fn open(path: String) -> Result<Arc<MediaFile>, Failure> {
    let address = MediaAddress::File(PathBuf::from(path));
    Ok(MediaFile::open(&address, &Tools::from_environment())?)
}

fn play(lanes: &[Box<dyn FrameSource>], on_screen: usize) {
    let shown = &lanes[..on_screen];
    for lane in shown {
        let first = lane.wait(MediaTime::ZERO, Duration::from_secs(5));
        if let Err(error) = first {
            println!("a lane shows nothing: {error}");
        }
    }
    let (mut most, mut missed, mut taken) = (PoolUse::default(), 0, 0);
    let started = Instant::now();
    while started.elapsed() < PLAYED {
        let at = MediaTime::from_seconds(started.elapsed().as_secs_f64());
        for lane in shown {
            taken += 1;
            missed += usize::from(!matches!(lane.take(at), Taken::Exact(_)));
        }
        let used = LanePool::shared().used();
        most.decoders = most.decoders.max(used.decoders);
        most.frame_bytes = most.frame_bytes.max(used.frame_bytes);
        most.reference_bytes = most.reference_bytes.max(used.reference_bytes);
        std::thread::sleep(TICK);
    }
    println!("missed {missed} of {taken} frames");
    println!("most used: {}", in_words(most));
}

fn report(step: &str) {
    println!(
        "{step}: {} | this process {} | decoder processes {}",
        in_words(LanePool::shared().used()),
        footprint(std::process::id()),
        decoder_processes()
    );
}

fn in_words(used: PoolUse) -> String {
    format!(
        "{} decoders, frames {} MB, references {} MB",
        used.decoders,
        used.frame_bytes / MEGABYTE,
        used.reference_bytes / MEGABYTE
    )
}

fn decoder_processes() -> String {
    let found = Command::new("pgrep").arg("VTDecoderXPC").output();
    let list = found.map_or_else(|_| Vec::new(), |output| output.stdout);
    let sizes = String::from_utf8_lossy(&list)
        .split_whitespace()
        .filter_map(|id| id.parse().ok())
        .map(|id| format!("{id}: {}", footprint(id)))
        .collect::<Vec<_>>();
    sizes.join(", ")
}

fn footprint(process: u32) -> String {
    let output = Command::new("footprint").arg(process.to_string()).output();
    let text = output.map_or_else(|_| Vec::new(), |output| output.stdout);
    String::from_utf8_lossy(&text)
        .lines()
        .find_map(|line| line.split_once("Footprint: "))
        .and_then(|(_, rest)| rest.split_once(" ("))
        .map_or("unknown".into(), |(size, _)| size.to_string())
}
