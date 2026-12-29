//! The app's icon in the Dock, with a bar while something is written.

use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::Bool;
use objc2_app_kit::{NSApplication, NSBezierPath, NSColor, NSCompositingOperation, NSImage};
use objc2_foundation::{NSPoint, NSRect, NSSize, ns_string};

const SIDE: f64 = 128.0;
/// Left, bottom, width and height of the bar.
const BAR: (f64, f64, f64, f64) = (14.0, 14.0, 100.0, 14.0);
const EDGE: f64 = 2.0;

fn rect((x, y, width, height): (f64, f64, f64, f64)) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
}

fn pill(area: (f64, f64, f64, f64), colour: &NSColor) {
    let round = area.3 / 2.0;
    colour.setFill();
    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect(area), round, round).fill();
}

fn with_bar(icon: Retained<NSImage>, part: f64) -> Retained<NSImage> {
    let draw = RcBlock::new(move |whole: NSRect| -> Bool {
        let copy = NSCompositingOperation::SourceOver;
        icon.drawInRect_fromRect_operation_fraction(whole, NSRect::ZERO, copy, 1.0);
        let (x, y, width, height) = BAR;
        pill(
            BAR,
            &NSColor::colorWithSRGBRed_green_blue_alpha(0.0, 0.0, 0.0, 0.75),
        );
        let thick = height - 2.0 * EDGE;
        let long = ((width - 2.0 * EDGE) * part.clamp(0.0, 1.0)).max(thick);
        let done = (x + EDGE, y + EDGE, long, thick);
        pill(
            done,
            &NSColor::colorWithSRGBRed_green_blue_alpha(1.0, 1.0, 1.0, 1.0),
        );
        Bool::YES
    });
    NSImage::imageWithSize_flipped_drawingHandler(NSSize::new(SIDE, SIDE), false, &draw)
}

/// How much is done, 0 to 1. None takes the bar away.
pub fn set_dock_progress(part: Option<f64>) {
    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(main);
    let icon = part.and_then(|part| {
        let icon = NSImage::imageNamed(ns_string!("NSApplicationIcon"))?;
        Some(with_bar(icon, part))
    });
    // SAFETY: without an image macOS shows the app's own icon again.
    unsafe { app.setApplicationIconImage(icon.as_deref()) };
}

#[cfg(test)]
mod tests {
    use objc2::AnyThread as _;

    use super::*;
    use objc2_app_kit::NSBitmapImageRep;

    #[test]
    fn the_bar_is_as_long_as_the_part_that_is_done() {
        let blank = NSImage::initWithSize(NSImage::alloc(), NSSize::new(SIDE, SIDE));
        let data = with_bar(blank, 0.5).TIFFRepresentation().unwrap();
        let drawn = NSBitmapImageRep::imageRepWithData(&data).unwrap();
        let scale = drawn.pixelsWide() as f64 / SIDE;
        let middle = SIDE - BAR.1 - BAR.3 / 2.0;
        let light = |x: f64| {
            let (x, y) = ((x * scale) as isize, (middle * scale) as isize);
            let colour = drawn.colorAtX_y(x, y).unwrap();
            colour.redComponent() > 0.5
        };
        assert!(light(BAR.0 + 0.4 * BAR.2));
        assert!(!light(BAR.0 + 0.6 * BAR.2));
    }
}
