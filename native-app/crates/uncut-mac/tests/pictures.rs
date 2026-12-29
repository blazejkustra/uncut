//! Pictures of VideoToolbox drawn without a copy, and buffers the encoder reads without one.
#![cfg(target_os = "macos")]

use std::sync::Arc;

use uncut_core::clip_box::{ClipBox, Rect};
use uncut_core::moves::Motion;
use uncut_core::transition::TransitionEffect;
use uncut_mac::decode::{NativePicture, mac_decoders};
use uncut_mac::import::native_importer;
use uncut_mac::output::surface_pool;
use uncut_media::test_support::{VIDEOS, open};
use uncut_media::{Frame, MediaTime, PixelLayout, Pixels};
use uncut_model::Fit;
use uncut_render::{
    Compositor, Content, FramePlan, FrameSet, Gpu, Layer, LayerId, OutputPool, Slot, readback_pool,
    upload_importer,
};

const CANVAS: (u32, u32) = (640, 360);

fn plan() -> FramePlan {
    let area = Rect {
        x: 20.0,
        y: 10.0,
        w: 600.0,
        h: 337.5,
    };
    FramePlan {
        canvas: CANVAS,
        background: [0.1, 0.2, 0.3, 1.0],
        layers: vec![Layer {
            item: "clip".to_owned(),
            content: Content::Footage,
            clip_box: Some(ClipBox {
                area,
                fit: Fit::Fill,
                scale: 1.0,
                grown: 1.0,
                opacity: 1.0,
                radius: 24.0,
                content: area,
            }),
            resting_area: None,
            opacity: 1.0,
            motion: Motion::default(),
            cut: TransitionEffect::default(),
            effects: None,
            faces: Vec::new(),
            matte: None,
            shaders: Vec::new(),
            local: 0.0,
            seconds: 0.0,
        }],
    }
}

fn frames(frame: &Arc<Frame>) -> FrameSet {
    let id = LayerId {
        item: "clip".to_owned(),
        slot: Slot::Picture,
    };
    FrameSet([(id, Arc::clone(frame))].into_iter().collect())
}

fn native(gpu: &Arc<Gpu>) -> Compositor {
    let importer = native_importer(gpu).expect("an importer");
    Compositor::new(Arc::clone(gpu), importer).expect("a compositor")
}

fn decoded(name: &str) -> Arc<Frame> {
    let at = MediaTime::from_seconds(0.4);
    let picture = mac_decoders().picture(&open(name), at, None);
    picture.unwrap_or_else(|error| panic!("{name}: {error}"))
}

#[test]
fn shared_pictures_look_like_uploaded_ones() {
    let gpu = Gpu::new().expect("a graphics processor");
    let mut shared = native(&gpu);
    let mut uploaded = Compositor::new(Arc::clone(&gpu), upload_importer()).expect("one");
    let mut checked = 0;
    for name in VIDEOS {
        let Ok(frame) = mac_decoders().picture(&open(name), MediaTime::from_seconds(0.4), None)
        else {
            continue;
        };
        if matches!(frame.pixels, Pixels::Memory(_)) {
            continue;
        }
        let copied = Arc::new(NativePicture::to_memory(&frame).expect("pixels"));
        let plan = plan();
        let ours = shared
            .read_back(&plan, &frames(&frame), CANVAS)
            .expect("a picture");
        let theirs = uploaded
            .read_back(&plan, &frames(&copied), CANVAS)
            .expect("a picture");
        assert!(ours == theirs, "{name} as {:?}", frame.layout);
        checked += 1;
    }
    assert!(checked >= 8, "only {checked} videos came from VideoToolbox");
}

/// Draws some pictures one after the other, so that buffers are used again.
fn encoded(pool: &mut dyn OutputPool, gpu: &Arc<Gpu>, frame: &Arc<Frame>) -> Vec<Arc<Frame>> {
    let mut compositor = native(gpu);
    let mut plan = plan();
    (1..=9)
        .map(|step| {
            plan.layers[0].opacity = f64::from(step) / 9.0;
            let planes = pool.acquire(gpu).expect("a buffer");
            let drawn = compositor.compose_planes(&plan, &frames(frame), &planes);
            let done = pool
                .finish(gpu, planes, drawn.expect("a picture"))
                .expect("a frame");
            // A native buffer goes back to the pool with its frame.
            Arc::new(NativePicture::to_memory(&done).expect("pixels"))
        })
        .collect()
}

#[test]
fn buffers_for_the_encoder_hold_the_same_pixels_as_those_read_back() {
    let gpu = Gpu::new().expect("a graphics processor");
    let frame = decoded("h264-bframes.mp4");
    for layout in [
        PixelLayout::Nv12,
        PixelLayout::P010,
        PixelLayout::Rgba16Float,
    ] {
        let mut surfaces = surface_pool(&gpu, CANVAS, layout).expect("a pool");
        let mut readback = readback_pool(&gpu, CANVAS, layout).expect("a pool");
        let ours = encoded(&mut *surfaces, &gpu, &frame);
        let theirs = encoded(&mut *readback, &gpu, &frame);
        for (index, (ours, theirs)) in ours.iter().zip(&theirs).enumerate() {
            assert_eq!(ours.layout, layout);
            assert_eq!(ours.colour, theirs.colour);
            assert!(bytes(ours) == bytes(theirs), "{layout:?}, picture {index}");
        }
        assert!(bytes(&ours[0]) != bytes(&ours[8]));
    }
}

fn bytes(frame: &Frame) -> Vec<u8> {
    let Pixels::Memory(planes) = &frame.pixels else {
        panic!("the pixels aren't in memory");
    };
    let shapes = frame.layout.planes(frame.size);
    let planes = planes.iter().zip(&shapes);
    planes
        .flat_map(|(plane, shape)| {
            let rows = 0..shape.height as usize;
            rows.flat_map(move |row| &plane.bytes[row * plane.stride..][..shape.row_bytes()])
        })
        .copied()
        .collect()
}
