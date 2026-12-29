//! The styles of captions, drawn as an export draws them.

use std::sync::Arc;

use serde_json::json;
use uncut_core::Timeline;
use uncut_core::captions::{CAPTION_STYLES, CaptionStyle};
use uncut_core::text::TEXT_LOOKS;
use uncut_engine::MediaLibrary;
use uncut_model::{Canvas, JsonField as _, Project, Theme};
use uncut_ui::host::Pixels;

use super::stills::{grabber, pixels};

const SIZE: (u32, u32) = (448, 140);
/// As the tiles they show in.
const GROUND: &str = "#1b1b1b";

pub fn draw_styles(
    footage: Arc<dyn MediaLibrary>,
    theme: Option<&Theme>,
) -> Vec<(&'static str, Pixels)> {
    let drawn = grabber(footage).and_then(|mut grabber| {
        let styles = CAPTION_STYLES.iter();
        let drawn = styles.filter_map(|style| {
            let timeline = sample(style, theme)?;
            let picture = grabber.grab(&timeline, 0.0, SIZE);
            Some(picture.map(|picture| (style.id, picture)))
        });
        drawn.collect::<Result<Vec<_>, _>>()
    });
    let pictures = drawn.unwrap_or_else(|error| {
        tracing::warn!("the caption styles can't be drawn: {error}");
        Vec::new()
    });
    let pictures = pictures.into_iter();
    pictures
        .map(|(id, picture)| (id, pixels(picture.size, picture.rgba)))
        .collect()
}

fn sample(style: &CaptionStyle, theme: Option<&Theme>) -> Option<Arc<Timeline>> {
    let canvas = json!({
        "width": SIZE.0, "height": SIZE.1, "fps": 30, "background": GROUND,
    });
    let item = style.sample(&Canvas::from_value(canvas.clone()).ok()?)?;
    let mut item = item.to_value();
    item["start"] = 0.into();
    let mut project = json!({
        "format": "uncut/0",
        "name": style.name,
        "canvas": canvas,
        "textLooks": TEXT_LOOKS,
        "media": [],
        "tracks": [
            { "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [] },
            { "id": "words", "kind": "text", "name": "Words", "items": [item] },
        ],
    });
    if let Some(theme) = theme {
        project["theme"] = theme.to_value();
    }
    let project = Project::from_value(project).ok()?;
    Some(Arc::new(Timeline::new(&Arc::new(project))))
}
