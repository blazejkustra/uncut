//! A logo alone on the backdrop that it is made for.

use std::fs;
use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use uncut_agent::hosts::Picture as Encoded;
use uncut_media::probe::svg_size;
use uncut_protocol::LogoSlot;
use uncut_scene::{Color, Node, NodeContent};

use super::Bench;
use super::frames::look_at;
use super::pictures::png;

const LARGEST: u64 = 5 * 1024 * 1024;
const SIZE: (u32, u32) = (640, 360);
/// How much of the backdrop a logo takes at most.
const ROOM: (f64, f64) = (0.8, 0.7);

fn backdrop(slot: LogoSlot) -> Color {
    let grey = match slot {
        LogoSlot::Light => 0xff,
        LogoSlot::Dark => 0x11,
        LogoSlot::Mark => 0x80,
    };
    let grey = grey as f32 / 255.0;
    Color([grey, grey, grey, 1.0])
}

pub fn draw_logo(bench: &mut Bench, file: &Path, slot: LogoSlot) -> Result<Encoded, String> {
    let (markup, size) = as_svg(bench, file)?;
    let logo = in_the_middle(markup, size);
    let drawn = bench.sketcher()?.draw(&[logo], backdrop(slot), SIZE);
    png(&drawn.map_err(|error| error.to_string())?)
}

fn as_svg(bench: &Bench, file: &Path) -> Result<(String, (u32, u32)), String> {
    let missing = |_| "the file is missing".to_owned();
    if fs::metadata(file).map_err(missing)?.len() > LARGEST {
        return Err("over 5 MB".to_owned());
    }
    let bytes = fs::read(file).map_err(missing)?;
    let ending = file.extension().unwrap_or_default().to_string_lossy();
    let kind = match ending.to_lowercase().as_str() {
        "svg" => {
            let markup = String::from_utf8_lossy(&bytes).into_owned();
            let size = svg_size(&markup).ok_or("it has no size of its own")?;
            return Ok((markup, size));
        }
        "png" => "png",
        "jpg" | "jpeg" => "jpeg",
        "webp" => "webp",
        "gif" => "gif",
        _ => return Err("not a picture".to_owned()),
    };
    let size = look_at(bench, file)?.size.ok_or("not a picture")?;
    let (width, height) = size;
    let data = STANDARD.encode(bytes);
    let markup = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}"><image width="{width}" height="{height}" href="data:image/{kind};base64,{data}"/></svg>"#
    );
    Ok((markup, size))
}

fn in_the_middle(markup: String, (width, height): (u32, u32)) -> Node {
    let (width, height) = (f64::from(width.max(1)), f64::from(height.max(1)));
    let (across, down) = (f64::from(SIZE.0), f64::from(SIZE.1));
    let scale = (across * ROOM.0 / width).min(down * ROOM.1 / height);
    let markup = NodeContent::Svg {
        markup: markup.into(),
    };
    Node {
        x: (across - width * scale) / 2.0,
        y: (down - height * scale) / 2.0,
        w: Some(width * scale),
        h: Some(height * scale),
        ..Node::new(markup)
    }
}
