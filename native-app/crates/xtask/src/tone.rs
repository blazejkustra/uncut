//! The tables that turn HDR colours into SDR ones, asked of ffmpeg.

use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};

use anyhow::{Context, bail, ensure};
use png::{BitDepth, ColorType, Encoder, chunk};

use crate::cargo;

/// Points along each side of a table.
const SIDE: usize = 65;
/// Peaks of mastering displays, in nits, between which the renderer mixes two tables.
const PQ_PEAKS: [u32; 4] = [600, 1000, 2000, 4000];
/// The display nearly all of them are, P3 with a D65 white: red, green, blue and white in steps of
/// 0.00002.
const DISPLAY: [u16; 8] = [34_000, 16_000, 13_250, 34_500, 7_500, 3_000, 15_635, 16_450];
const DARKEST: u32 = 50;
const STEPS_PER_NIT: u32 = 10_000;

struct Table {
    name: String,
    /// The transfer function as ffmpeg knows it.
    transfer: &'static str,
    peak: Option<u32>,
}

pub fn run() -> anyhow::Result<()> {
    let folder = cargo::workspace_manifest().with_file_name("assets/tone");
    fs::create_dir_all(&folder)?;
    let every_colour = every_colour();
    for table in tables() {
        let points = mapped(&picture(&every_colour, table.peak)?, table.transfer)?;
        ensure!(
            points.len() == every_colour.len(),
            "ffmpeg gave {} bytes, not {}",
            points.len(),
            every_colour.len()
        );
        let file = folder.join(table.name).with_extension("rgb16");
        fs::write(&file, &points)?;
        println!("tone: {} has {} bytes", file.display(), points.len());
    }
    Ok(())
}

fn tables() -> Vec<Table> {
    let untold = [("hlg", "arib-std-b67"), ("pq", "smpte2084")].map(|(name, transfer)| Table {
        name: name.to_owned(),
        transfer,
        peak: None,
    });
    let pq = PQ_PEAKS.map(|peak| Table {
        name: format!("pq-{peak}"),
        transfer: "smpte2084",
        peak: Some(peak),
    });
    untold.into_iter().chain(pq).collect()
}

/// All points of a table, 16 bits per channel. Red changes fastest, then green, and blue from row
/// to row.
fn every_colour() -> Vec<u8> {
    let level = |step: usize| ((step * usize::from(u16::MAX) + SIDE / 2) / (SIDE - 1)) as u16;
    let mut points = Vec::with_capacity(SIDE.pow(3) * 6);
    for blue in 0..SIDE {
        for green in 0..SIDE {
            for red in 0..SIDE {
                let colour = [red, green, blue].map(level);
                points.extend(colour.iter().flat_map(|value| value.to_be_bytes()));
            }
        }
    }
    points
}

/// A PNG, since that can tell ffmpeg which display the picture was made on.
fn picture(points: &[u8], peak: Option<u32>) -> anyhow::Result<Vec<u8>> {
    let mut file = Vec::new();
    let mut encoder = Encoder::new(&mut file, (SIDE * SIDE) as u32, SIDE as u32);
    encoder.set_color(ColorType::Rgb);
    encoder.set_depth(BitDepth::Sixteen);
    let mut writer = encoder.write_header()?;
    if let Some(peak) = peak {
        let colours = DISPLAY.map(u16::to_be_bytes).concat();
        let light = [peak * STEPS_PER_NIT, DARKEST]
            .map(u32::to_be_bytes)
            .concat();
        writer.write_chunk(chunk::mDCV, &[colours, light].concat())?;
    }
    writer.write_image_data(points)?;
    writer.finish()?;
    Ok(file)
}

fn mapped(picture: &[u8], transfer: &str) -> anyhow::Result<Vec<u8>> {
    let filter = format!(
        "setparams=colorspace=gbr:range=pc,scale=in_transfer={transfer}:in_primaries=bt2020:\
         out_transfer=bt709:out_primaries=bt709:intent=perceptual"
    );
    let mut ffmpeg = Command::new("ffmpeg")
        .args(["-v", "error", "-threads", "2", "-filter_threads", "2"])
        .args(["-f", "png_pipe", "-i", "-", "-vf", &filter])
        .args(["-f", "rawvideo", "-pix_fmt", "rgb48le", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .context("ffmpeg 8 or later has to be on the PATH")?;
    let mut input = ffmpeg.stdin.take().context("ffmpeg takes no input")?;
    let output = std::thread::scope(|scope| {
        scope.spawn(move || input.write_all(picture));
        ffmpeg.wait_with_output()
    })?;
    if !output.status.success() {
        bail!("ffmpeg ended with {}", output.status);
    }
    Ok(output.stdout)
}
