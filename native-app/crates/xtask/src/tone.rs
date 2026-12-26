//! The tables that turn HDR colours into SDR ones, asked of ffmpeg.

use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};

use anyhow::{Context, bail, ensure};

use crate::cargo;

/// Points along each side of a table.
const SIDE: usize = 65;
/// A table's name and the transfer function ffmpeg knows it by.
const TABLES: [(&str, &str); 2] = [("hlg", "arib-std-b67"), ("pq", "smpte2084")];

pub fn run() -> anyhow::Result<()> {
    let folder = cargo::workspace_manifest().with_file_name("assets/tone");
    fs::create_dir_all(&folder)?;
    let every_colour = every_colour();
    for (name, transfer) in TABLES {
        let table = mapped(&every_colour, transfer)?;
        let file = folder.join(name).with_extension("rgb16");
        fs::write(&file, &table)?;
        println!("tone: {} has {} bytes", file.display(), table.len());
    }
    Ok(())
}

/// A picture of all points of the table, 16 bits per channel. Red changes fastest, then green, and
/// blue from row to row.
fn every_colour() -> Vec<u8> {
    let level = |step: usize| ((step * usize::from(u16::MAX) + SIDE / 2) / (SIDE - 1)) as u16;
    let mut picture = Vec::with_capacity(SIDE.pow(3) * 6);
    for blue in 0..SIDE {
        for green in 0..SIDE {
            for red in 0..SIDE {
                let colour = [red, green, blue].map(level);
                picture.extend(colour.iter().flat_map(|value| value.to_le_bytes()));
            }
        }
    }
    picture
}

fn mapped(picture: &[u8], transfer: &str) -> anyhow::Result<Vec<u8>> {
    let size = format!("{}x{SIDE}", SIDE * SIDE);
    let filter = format!(
        "setparams=colorspace=gbr:range=pc,scale=in_transfer={transfer}:in_primaries=bt2020:\
         out_transfer=bt709:out_primaries=bt709:intent=perceptual"
    );
    let mut ffmpeg = Command::new("ffmpeg")
        .args(["-v", "error", "-threads", "2", "-filter_threads", "2"])
        .args(["-f", "rawvideo", "-pix_fmt", "rgb48le", "-s", &size])
        .args(["-i", "-", "-vf", &filter])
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
    ensure!(
        output.stdout.len() == picture.len(),
        "ffmpeg gave {} bytes, not {}",
        output.stdout.len(),
        picture.len()
    );
    Ok(output.stdout)
}
