use uncut_compat::number::to_text;

use super::Findings;
use crate::check::Finding;
use crate::context::Context;

const FEED_SHAPE: f64 = 4.0 / 5.0;

pub(crate) fn canvas_format(context: &Context, findings: &mut Findings) {
    let canvas = &context.project.canvas;
    if (canvas.width / canvas.height - FEED_SHAPE).abs() < 0.01 {
        return;
    }
    let (width, height) = (to_text(canvas.width), to_text(canvas.height));
    let message = format!(
        "The canvas is {width}×{height}; for X and other phone feeds, 4:5 (1080×1350) shows bigger, while 16:9 is right for YouTube and sites."
    );
    findings.add(Finding::new("canvas-format", message).hint(
        "Pick the format when you make the project; keep this one if it's for a landscape screen.",
    ));
}
