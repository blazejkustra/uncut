//! How a small copy of some footage looks beside an export of the original, and what it takes on the
//! disk: `copy_look <footage>... [--codec h264|hevc] [--quality 0-1] [--most Mbit/s] [--ffmpeg]
//! [--keep folder]`.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use std::{env, fs};

use serde_json::json;
use uncut_engine::Grabber;
use uncut_engine::test_support::{Shelf, clip, film};
use uncut_mac::encode::{SMALL_COPY_QUALITY, SmallCopyQuality, draw_small_copy};
use uncut_media::test_support::tools;
use uncut_media::tools::{Hold, Reins};
use uncut_media::{Cancel, Codec, Makers, SmallCopy, make_small_copy, weigh};

#[path = "../tests/all/copies/looks/mod.rs"]
mod looks;

use self::looks::{alike, colour_apart};

const VIEWS: [(u32, u32); 3] = [(1280, 720), (960, 540), (640, 360)];
/// How many pictures are compared, spread over the footage.
const PICTURES: u32 = 12;

type Outcome<T> = Result<T, Box<dyn Error>>;

struct Options {
    footage: Vec<PathBuf>,
    quality: SmallCopyQuality,
    by_ffmpeg: bool,
    /// Where the copies stay, under the names of the footage.
    keep: Option<PathBuf>,
    /// Where copies made elsewhere are, under the names of the footage.
    copies: Option<PathBuf>,
}

fn main() -> Outcome<()> {
    let options = read_options()?;
    println!("{:?}", options.quality);
    let folder = tempfile::tempdir()?;
    for path in &options.footage {
        let copy = make(path, folder.path(), &options)?;
        let best = folder.path().join("best.mp4");
        draw_small_copy(&tools(), path, &best, &finest(), &mut |_| {})?;
        compare(path, &copy, &best)?;
        if let (Some(folder), Some(name)) = (&options.keep, path.file_name()) {
            fs::copy(&copy, folder.join(name))?;
        }
        fs::remove_file(copy)?;
        fs::remove_file(best)?;
    }
    Ok(())
}

/// Nothing is lost but three quarters of the colour samples, as in every video of this format.
fn finest() -> SmallCopyQuality {
    SmallCopyQuality {
        codec: Codec::H264,
        share: 1.0,
        most_bits: None,
    }
}

fn read_options() -> Outcome<Options> {
    let mut options = Options {
        footage: Vec::new(),
        quality: SMALL_COPY_QUALITY,
        by_ffmpeg: false,
        keep: None,
        copies: None,
    };
    let mut arguments = env::args().skip(1);
    while let Some(argument) = arguments.next() {
        let mut value = || arguments.next().ok_or(format!("{argument} needs a value"));
        match argument.as_str() {
            "--codec" if value()? == "hevc" => options.quality.codec = Codec::Hevc,
            "--codec" => options.quality.codec = Codec::H264,
            "--quality" => options.quality.share = value()?.parse()?,
            "--most" => {
                let most: f64 = value()?.parse()?;
                options.quality.most_bits =
                    (most > 0.0).then_some(most * 1e6 / (1280.0 * 720.0 * 30.0));
            }
            "--keep" => options.keep = Some(value()?.into()),
            "--copies" => options.copies = Some(value()?.into()),
            "--ffmpeg" => options.by_ffmpeg = true,
            path => options.footage.push(path.into()),
        }
    }
    Ok(options)
}

fn make(path: &Path, folder: &Path, options: &Options) -> Outcome<PathBuf> {
    let tools = tools();
    let to = folder.join("copy.mp4");
    if let (Some(copies), Some(name)) = (&options.copies, path.file_name()) {
        fs::copy(copies.join(name), &to)?;
        return Ok(to);
    }
    if !options.by_ffmpeg {
        draw_small_copy(&tools, path, &to, &options.quality, &mut |_| {})?;
        return Ok(to);
    }
    let weight = weigh(&tools, path)?;
    let copy = SmallCopy {
        project: folder,
        media_id: "m",
        path,
        key: &weight.key(path)?,
    };
    let reins = Reins {
        cancel: Cancel::default(),
        hold: Hold::default(),
        limit: Duration::from_secs(600),
    };
    let makers = Makers {
        tools: &tools,
        drawer: None,
    };
    Ok(make_small_copy(
        &makers,
        &copy,
        &weight,
        &reins,
        &mut |_| {},
    )?)
}

fn compare(path: &Path, copy: &Path, best: &Path) -> Outcome<()> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let shelf = Arc::new(Shelf::default());
    shelf.put_file("original", path.to_path_buf());
    shelf.put_file("copy", copy.to_path_buf());
    shelf.put_file("best", best.to_path_buf());
    let platform = uncut_mac::platform(tools())?;
    let mut grabber = Grabber::new(platform, shelf)?;
    let seconds = weigh(&tools(), copy)?.seconds;
    let megabits = fs::metadata(copy)?.len() as f64 * 8.0 / seconds / 1e6;
    println!("{name}: {megabits:.2} Mbit/s over {seconds:.1} s");
    let frames = (seconds * 30.0).round() as u32;
    for view in VIEWS {
        let (mut similar, mut colour, mut colour_of_best) = (1.0_f64, 0.0_f64, 0.0_f64);
        for picture in 0..PICTURES {
            let frame = f64::from(frames * picture / PICTURES);
            let mut grab = |media: &str| {
                let timeline = film(30.0, &[clip("one", media, 0, frames, json!({}))]);
                grabber.grab(&timeline, frame, view)
            };
            let (original, copy, best) = (grab("original")?, grab("copy")?, grab("best")?);
            similar = similar.min(alike(&original, &copy));
            colour = colour.max(colour_apart(&original, &copy));
            colour_of_best = colour_of_best.max(colour_apart(&best, &copy));
        }
        println!(
            "  {}x{}: SSIM {similar:.4}, colours {colour:.1} from the export, {colour_of_best:.1} \
             after the same 4:2:0 step",
            view.0, view.1
        );
    }
    Ok(())
}
