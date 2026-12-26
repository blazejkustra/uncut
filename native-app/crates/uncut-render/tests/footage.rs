//! Footage against what ffmpeg makes of the same pixels.

mod common;

use std::sync::Arc;

use common::{alone, decoded, likeness, through_ffmpeg};
use uncut_media::colour::UNSPECIFIED;
use uncut_media::{Colour, Frame, PixelLayout, Pixels, Plane, Rotation};

/// Colour samples lie on every second column. ffmpeg takes them for being between two unless told.
const SITED: &str = "in_h_chr_pos=0:in_v_chr_pos=128:out_h_chr_pos=0:out_v_chr_pos=128";
const SCALED: &str = "flags=bicubic+accurate_rnd+full_chroma_int";
const TO_709: &str = "out_transfer=bt709:out_primaries=bt709:out_color_matrix=bt709:out_range=tv";

fn scaled(size: (u32, u32)) -> String {
    format!("scale=w={}:h={}:{SCALED}:{SITED}", size.0, size.1)
}

fn check(name: &str, frame: &Arc<Frame>, filters: &str, size: (u32, u32), limits: (f64, f64)) {
    let expected = through_ffmpeg(frame, filters, size);
    let drawn = alone(frame, size);
    let likeness = likeness(&drawn, &expected, 3);
    println!(
        "{name} at {size:?}: SSIM {:.4}, mean difference {:.2}",
        likeness.ssim, likeness.mean
    );
    assert!(likeness.ssim >= limits.0, "{name}: SSIM {}", likeness.ssim);
    assert!(likeness.mean <= limits.1, "{name}: mean {}", likeness.mean);
}

#[test]
fn every_layout_looks_as_in_ffmpeg() {
    for name in ["h264-bframes.mp4", "h264-full-range.mp4", "hevc-10bit.mov"] {
        let frame = tagged(&decoded(name, 0.5));
        for size in [(640, 360), (480, 270), (1066, 600), (212, 120)] {
            check(name, &frame, &scaled(size), size, (0.99, 1.0));
        }
        let interleaved = interleaved(&frame);
        assert_eq!(
            alone(&frame, (480, 270)).rgba.len(),
            alone(&interleaved, (480, 270)).rgba.len()
        );
        let size = (480, 270);
        check(name, &interleaved, &scaled(size), size, (0.99, 1.0));
    }
}

/// The same pixels, said to be BT.709 when the file doesn't say what they are.
fn tagged(frame: &Arc<Frame>) -> Arc<Frame> {
    let is_known = frame.colour.matrix != UNSPECIFIED;
    let matrix = if is_known { frame.colour.matrix } else { 1 };
    Arc::new(Frame {
        colour: Colour {
            matrix,
            ..frame.colour
        },
        ..Frame::clone(frame)
    })
}

/// The same picture with the colours in one plane, as the Mac's decoder gives it.
fn interleaved(frame: &Arc<Frame>) -> Arc<Frame> {
    let Pixels::Memory(planes) = &frame.pixels else {
        panic!("the pixels aren't in memory");
    };
    let shapes = frame.layout.planes(frame.size);
    let is_10_bit = frame.layout == PixelLayout::I420P10;
    let sample = if is_10_bit { 2 } else { 1 };
    let raised = |bytes: &[u8]| match *bytes {
        [low, high] => (u16::from_le_bytes([low, high]) << 6)
            .to_le_bytes()
            .to_vec(),
        _ => bytes.to_vec(),
    };
    let samples = |plane: usize| {
        let (plane, shape) = (&planes[plane], &shapes[plane]);
        let rows = (0..shape.height as usize)
            .flat_map(move |row| &plane.bytes[row * plane.stride..][..shape.row_bytes()]);
        rows.copied().collect::<Vec<u8>>()
    };
    let luma: Vec<u8> = samples(0).chunks(sample).flat_map(raised).collect();
    let (blue, red) = (samples(1), samples(2));
    let pairs = blue.chunks(sample).zip(red.chunks(sample));
    let chroma: Vec<u8> = pairs
        .flat_map(|(blue, red)| [raised(blue), raised(red)].concat())
        .collect();
    Arc::new(Frame {
        layout: if is_10_bit {
            PixelLayout::P010
        } else {
            PixelLayout::Nv12
        },
        pixels: Pixels::Memory(vec![
            Plane {
                bytes: luma.into(),
                stride: shapes[0].row_bytes(),
            },
            Plane {
                bytes: chroma.into(),
                stride: shapes[1].row_bytes() * 2,
            },
        ]),
        ..Frame::clone(frame)
    })
}

#[test]
fn hdr_is_mapped_as_ffmpeg_maps_it() {
    for (name, transfer) in [("hlg.mp4", "arib-std-b67"), ("pq.mp4", "smpte2084")] {
        let frame = decoded(name, 0.5);
        assert!(frame.colour.hdr().is_some(), "{name} is tagged");
        let map =
            format!("scale=in_transfer={transfer}:in_primaries=bt2020:{TO_709}:intent=perceptual");
        for size in [(640, 360), (480, 270)] {
            // Its tone mapping ignores where colour samples lie, so they are spread before it.
            let spread = |size| format!("{},format=yuv444p10le", scaled(size));
            let as_proxies = format!("{},{map},format=yuv444p10le", spread(size));
            check(name, &frame, &as_proxies, size, (0.99, 1.5));
            let as_exports = format!("{},{map},{}", spread(frame.size), scaled(size));
            check(name, &frame, &as_exports, size, (0.985, 1.5));
        }
    }
}

#[test]
fn a_small_video_without_tags_has_the_colours_of_old_television() {
    let untagged = Arc::new(Frame {
        colour: Colour::default(),
        ..Frame::clone(&decoded("h264-bframes.mp4", 0.5))
    });
    let map = "setparams=colorspace=smpte170m:color_primaries=smpte170m:color_trc=smpte170m:range=tv,\
               colorspace=all=bt709:format=yuv420p,";
    let size = (640, 360);
    let filters = format!("{map}{}", scaled(size));
    check("untagged", &untagged, &filters, size, (0.99, 1.0));
}

#[test]
fn turned_pictures_stand_upright() {
    let frame = decoded("h264-bframes.mp4", 0.5);
    let turns = [
        (Rotation::Clockwise90, "transpose=clock"),
        (Rotation::Half, "hflip,vflip"),
        (Rotation::Clockwise270, "transpose=cclock"),
    ];
    for (rotation, filter) in turns {
        let turned = Arc::new(Frame {
            rotation,
            ..Frame::clone(&frame)
        });
        let size = if rotation.swaps_sides() {
            (360, 640)
        } else {
            (640, 360)
        };
        let filters = format!("{},format=gbrp,{filter}", scaled(frame.size));
        check(
            &format!("{rotation:?}"),
            &turned,
            &filters,
            size,
            (0.99, 1.0),
        );
    }
}
