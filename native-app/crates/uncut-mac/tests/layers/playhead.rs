//! The playhead's line as Core Animation draws it, in a real window.

use std::ptr::NonNull;

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSAutoresizingMaskOptions, NSView, NSWindow};
use objc2_foundation::{NSRect, NSSize};
use objc2_quartz_core::CATransaction;
use uncut_mac::window::{Composer, GpuiView, Line};

use crate::windows::open_window;

const SIZE: (f64, f64) = (200.0, 100.0);
const LARGER: (f64, f64) = (260.0, 170.0);
const PLACE: [f64; 4] = [60.0, 20.0, 1.0, 30.0];
const LOWER: [f64; 4] = [60.0, 90.0, 1.0, 40.0];
const CAP: f64 = 11.0;

define_class!(
    // SAFETY: NSView may be subclassed, and the class has no Drop.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    struct FlippedView;

    impl FlippedView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }
    }
);

impl FlippedView {
    fn new(main: MainThreadMarker, frame: NSRect) -> Retained<Self> {
        // SAFETY: NSView's init takes a frame.
        unsafe { msg_send![Self::alloc(main), initWithFrame: frame] }
    }
}

pub fn check(main: MainThreadMarker) {
    let mut wrong = Vec::new();
    for is_flipped in [false, true] {
        for scale in [1.0, 2.0] {
            let mut check = |what: &str, place: [f64; 4], change: &dyn Fn(&Scene)| {
                let scene = Scene::open(main, is_flipped);
                scene.line.place(Some(PLACE));
                CATransaction::flush();
                change(&scene);
                if let Err(seen) = scene.picture(scale).check(place, scale) {
                    wrong.push(format!(
                        "{what}, flipped host: {is_flipped}, scale {scale}: {seen}"
                    ));
                }
            };
            check("placed", PLACE, &|_| ());
            check("after a resize", PLACE, &|scene| scene.resize(LARGER));
            check("placed after a resize", LOWER, &|scene| {
                scene.resize(LARGER);
                scene.line.place(Some(LOWER));
            });
            check("after the host turned", PLACE, &|scene| {
                let host = scene.host.layer().expect("a layer");
                host.setGeometryFlipped(!is_flipped);
                scene.line.place(Some(PLACE));
            });
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
    a_resize_animates_nothing(main);
    a_dropped_line_leaves_nothing(main);
}

fn a_resize_animates_nothing(main: MainThreadMarker) {
    let scene = Scene::open(main, false);
    scene.line.place(Some(PLACE));
    CATransaction::flush();
    scene.resize(LARGER);
    let host = scene.host.layer().expect("a layer");
    // SAFETY: nobody changes the list meanwhile.
    let layers = unsafe { host.sublayers() }.expect("the line's layers");
    let moving = layers.iter().filter_map(|layer| layer.animationKeys());
    assert_eq!(moving.count(), 0);
}

fn a_dropped_line_leaves_nothing(main: MainThreadMarker) {
    let Scene { host, line, .. } = Scene::open(main, false);
    let layer = host.layer().expect("a layer");
    // SAFETY: nobody changes the list meanwhile.
    let count = || unsafe { layer.sublayers() }.map_or(0, |layers| layers.len());
    assert_eq!(count(), 1);
    drop(line);
    assert_eq!(count(), 0);
}

struct Scene {
    window: Retained<NSWindow>,
    host: Retained<NSView>,
    line: Line,
}

impl Scene {
    fn open(main: MainThreadMarker, is_flipped: bool) -> Self {
        let window = open_window(main, SIZE);
        let content = window.contentView().expect("a view");
        let frame = content.bounds();
        let host = match is_flipped {
            false => NSView::initWithFrame(NSView::alloc(main), frame),
            true => Retained::into_super(FlippedView::new(main, frame)),
        };
        host.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        host.setWantsLayer(true);
        content.addSubview(&host);
        // SAFETY: a live view, on the main thread.
        let view = unsafe { GpuiView::new(NonNull::from(&*host).cast()) }.expect("a view");
        let line = Line::open(&view, [0.0, 1.0, 0.0, 1.0]).expect("a line");
        Self { window, host, line }
    }

    fn resize(&self, (width, height): (f64, f64)) {
        self.window.setContentSize(NSSize::new(width, height));
        CATransaction::flush();
    }

    fn picture(self, scale: f64) -> Picture {
        let composer = Composer::new().expect("a GPU");
        let pixels = composer.compose(&self.window, scale).expect("a picture");
        let is_line = |[red, green, _, _]: &&[u8; 4]| *green > 120 && *red < 120;
        let rows = pixels.rows.iter();
        Picture(rows.map(|row| row.iter().filter(is_line).count()).collect())
    }
}

/// How many pixels each row has of the line, from the top.
struct Picture(Vec<usize>);

impl Picture {
    fn check(&self, [_, y, _, height]: [f64; 4], scale: f64) -> Result<(), String> {
        let rows = || self.0.iter().enumerate().filter(|(_, count)| **count > 0);
        let first = rows().next().map(|(row, _)| row);
        let last = rows().next_back().map(|(row, _)| row + 1);
        let widths = first
            .zip(last)
            .map(|(first, last)| (self.0[first], self.0[last - 1]));
        let pixels = |points: f64| (points * scale) as usize;
        let seen = (first, last, widths);
        let asked = (
            Some(pixels(y)),
            Some(pixels(y + height)),
            Some((pixels(CAP), pixels(1.0))),
        );
        (seen == asked).then_some(()).ok_or(format!(
            "first row, end and the widths there are {seen:?}, not {asked:?}"
        ))
    }
}
