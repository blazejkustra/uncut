//! Pictures and short animations that the agent writes as code, or Claude when the user asks in the
//! Generate tab.

use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::LazyLock;

use regex::Regex;
use tokio_util::sync::CancellationToken;
use uncut_media::probe::svg_size;

use super::services::{NewFile, Status, with_extension};

pub const ID: &str = "generate.svg";
pub const SIZES: [&str; 5] = ["canvas", "1920x1080", "1080x1920", "1080x1350", "1024x1024"];
/// How long an animation may be asked to be in the Generate tab, in seconds.
pub const LENGTHS: [f64; 4] = [3.0, 5.0, 8.0, 10.0];
pub const USUAL_LENGTH: f64 = 5.0;
pub const LONGEST: f64 = 12.0;
const SMALLEST_SIDE: u32 = 16;
const LARGEST_SIDE: u32 = 4096;
const LARGEST_DRAWING: usize = 512 * 1024;

fn pattern(pattern: &str) -> Regex {
    Regex::new(pattern).expect("the pattern is a constant")
}

static BEFORE_SVG: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"(?is)^\s*(<\?xml[^>]*>\s*)?(<!--.*?-->\s*)?(<!doctype svg[^>]*>\s*)?")
});
static OPENING: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?i)^<svg\b[^>]*>"));
static FENCED: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?is)```(?:svg|html|xml|js|javascript)?\s*\n(.*?)```"));
static DRAWING: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?is)<svg\b.*</svg>"));
static SIZE: LazyLock<Regex> = LazyLock::new(|| pattern(r"^([0-9]{2,4})x([0-9]{2,4})$"));
static HAS_SIZE: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?i)\b(viewBox|width)\s*="));

/// What to draw, in pixels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub prompt: String,
    pub size: (u32, u32),
}

/// An animation, and the file it goes to.
#[derive(Clone, Debug, PartialEq)]
pub struct Film {
    pub prompt: String,
    /// The scene script, when the agent wrote it already.
    pub script: Option<String>,
    pub size: (u32, u32),
    pub seconds: f64,
    pub out: PathBuf,
}

/// Asks the user's own Claude for a drawing, without tools.
pub trait Draws: Send + Sync {
    /// Everything it answered.
    fn draw(
        &self,
        question: String,
        rules: &'static str,
        cancel: CancellationToken,
    ) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send>>;

    /// Draws an animation into its file.
    fn animate(
        &self,
        film: Film,
        status: Status,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send>>;
}

pub const RULES: &str = "\
You draw one self-contained picture for a video editor and answer with the markup only: no \
explanation, no code fences.
Rules: an SVG document with a viewBox of the given size; no external resources (no links, fonts, \
images or scripts from the network; images only as data: URLs), no scripts, no animations, system \
fonts only (-apple-system, Helvetica, Arial, monospace).";

pub fn question(wanted: &Wanted) -> String {
    let (width, height) = wanted.size;
    format!(
        "A still picture, {width}x{height} pixels.\nWhat to draw: {}",
        wanted.prompt
    )
}

/// The canvas, or "WIDTHxHEIGHT".
pub fn pixels(size: Option<&str>, canvas: (u32, u32)) -> Option<(u32, u32)> {
    let size = size.filter(|size| !size.is_empty() && *size != "canvas");
    let Some(size) = size else {
        return Some(canvas);
    };
    let sides = SIZE.captures(size)?;
    let side = |at: usize| {
        let side: u32 = sides[at].parse().ok()?;
        (SMALLEST_SIDE..=LARGEST_SIDE)
            .contains(&side)
            .then_some(side)
    };
    Some((side(1)?, side(2)?))
}

/// The drawing inside an answer.
pub fn drawing_in(answer: &str) -> Option<String> {
    let fenced = FENCED.captures(answer).and_then(|found| found.get(1));
    let text = fenced.map_or(answer, |fenced| fenced.as_str());
    Some(DRAWING.find(text)?.as_str().to_string())
}

/// The scene script inside an answer.
pub fn script_in(answer: &str) -> Option<String> {
    let fenced = FENCED.captures(answer).and_then(|found| found.get(1));
    let script = fenced.map_or(answer, |fenced| fenced.as_str());
    script
        .contains("export default")
        .then(|| script.to_string())
}

/// Even sides, which a video needs.
pub fn film_size((width, height): (u32, u32)) -> (u32, u32) {
    (width.next_multiple_of(2), height.next_multiple_of(2))
}

/// Checks a drawing and writes it. One without a size of its own gets the asked one.
pub async fn write(markup: &str, size: (u32, u32), out: &Path) -> Result<NewFile, String> {
    if markup.len() > LARGEST_DRAWING {
        return Err(format!(
            "content is over {} KB; keep it simple (no embedded videos or large images).",
            LARGEST_DRAWING / 1024
        ));
    }
    let sized = sized(markup, size).ok_or("content must be an SVG document (<svg …>…</svg>).")?;
    svg_size(&sized).ok_or("content isn't an SVG document.")?;
    NewFile::write(with_extension(out, "svg"), sized.as_bytes()).await
}

fn sized(markup: &str, (width, height): (u32, u32)) -> Option<String> {
    let start = BEFORE_SVG.find(markup).map_or(0, |found| found.end());
    let (before, drawing) = markup.split_at(start);
    let opening = OPENING.find(drawing)?;
    if !drawing.trim_end().to_ascii_lowercase().ends_with("</svg>") {
        return None;
    }
    if HAS_SIZE.is_match(opening.as_str()) {
        return Some(markup.to_string());
    }
    let rest = &drawing["<svg".len()..];
    Some(format!(
        "{before}<svg width=\"{width}\" height=\"{height}\"{rest}"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_the_canvas_or_pixels() {
        let canvas = (1280, 720);
        assert_eq!(pixels(None, canvas), Some(canvas));
        assert_eq!(pixels(Some("canvas"), canvas), Some(canvas));
        assert_eq!(pixels(Some("1080x1350"), canvas), Some((1080, 1350)));
        for wrong in ["12x100", "5000x100", "16:9", "100", "100x100x100"] {
            assert_eq!(pixels(Some(wrong), canvas), None, "{wrong}");
        }
    }

    #[test]
    fn a_drawing_is_found_in_an_answer() {
        let drawing = "<svg viewBox=\"0 0 9 9\"><path/></svg>";
        for answer in [
            drawing.to_string(),
            format!("Here it is:\n```svg\n{drawing}\n```\nEnjoy."),
            format!("Sure! {drawing} Done."),
        ] {
            assert_eq!(drawing_in(&answer).as_deref(), Some(drawing));
        }
        assert_eq!(drawing_in("I can't draw that."), None);
    }

    #[test]
    fn a_script_is_found_in_an_answer() {
        let script = "export default () => [];";
        let fenced = format!("Here it is:\n```js\n{script}\n```");
        assert_eq!(script_in(&fenced).unwrap().trim(), script);
        assert_eq!(script_in(script).as_deref(), Some(script));
        assert_eq!(script_in("<svg></svg>"), None);
    }

    #[test]
    fn a_drawing_without_a_size_gets_the_asked_one() {
        let size = (640, 360);
        assert_eq!(
            sized("<svg><path/></svg>", size).unwrap(),
            "<svg width=\"640\" height=\"360\"><path/></svg>"
        );
        let own = "<?xml version=\"1.0\"?>\n<svg viewBox=\"0 0 1 1\"></svg>\n";
        assert_eq!(sized(own, size).unwrap(), own);
        assert_eq!(sized("<div>hello</div>", size), None);
        assert_eq!(sized("<svg><path/>", size), None);
    }
}
