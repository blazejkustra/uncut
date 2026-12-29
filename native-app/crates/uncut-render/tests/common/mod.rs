#![allow(dead_code, reason = "every test file uses a part of it")]

use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::Arc;

use uncut_core::clip_box::{ClipBox, Rect};
use uncut_core::moves::Motion;
use uncut_core::transition::TransitionEffect;
use uncut_media::test_support::{Channel, open, ssim, tools};
use uncut_media::{Colour, Frame, MediaTime, PixelLayout, Pixels, pipe_decoders};
use uncut_model::Fit;
use uncut_render::{
    Compositor, Content, FramePlan, FrameSet, Gpu, Layer, LayerId, Picture, Slot, upload_importer,
};

pub const CANVAS: (u32, u32) = (1920, 1080);

pub fn compositor() -> Compositor {
    let gpu = Gpu::new().expect("a graphics processor");
    Compositor::new(gpu, upload_importer()).expect("a compositor")
}

pub fn decoded(name: &str, seconds: f64) -> Arc<Frame> {
    let at = MediaTime::from_seconds(seconds);
    pipe_decoders(&tools())
        .picture(&open(name), at, None)
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

pub fn layer(item: &str, content: Content) -> Layer {
    Layer {
        item: item.to_owned(),
        content,
        clip_box: None,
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
    }
}

pub fn plan(canvas: (u32, u32), layers: Vec<Layer>) -> FramePlan {
    FramePlan {
        canvas,
        background: [0.0, 0.0, 0.0, 1.0],
        layers,
    }
}

pub fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect { x, y, w, h }
}

pub fn boxed(area: Rect, content: Rect) -> ClipBox {
    ClipBox {
        area,
        fit: Fit::Fill,
        scale: 1.0,
        grown: 1.0,
        opacity: 1.0,
        radius: 0.0,
        content,
    }
}

pub fn frames(entries: &[(&str, &Arc<Frame>)]) -> FrameSet {
    let entry = |(item, frame): &(&str, &Arc<Frame>)| {
        let id = LayerId {
            item: (*item).to_owned(),
            slot: Slot::Picture,
        };
        (id, Arc::clone(frame))
    };
    FrameSet(entries.iter().map(entry).collect())
}

/// One frame over the whole canvas, which has its shape.
pub fn alone(frame: &Arc<Frame>, size: (u32, u32)) -> Picture {
    let plan = plan(CANVAS, vec![layer("clip", Content::Footage)]);
    let picture = compositor().read_back(&plan, &frames(&[("clip", frame)]), size);
    picture.expect("a picture")
}

/// What ffmpeg makes of a frame's pixels with these filters, as RGB.
pub fn through_ffmpeg(frame: &Frame, filters: &str, size: (u32, u32)) -> Vec<u8> {
    let format = match frame.layout {
        PixelLayout::Nv12 => "nv12",
        PixelLayout::P010 => "p010le",
        PixelLayout::I420 => "yuv420p",
        PixelLayout::I420P10 => "yuv420p10le",
        PixelLayout::Rgba8 => "rgba",
        PixelLayout::Rgba16Float => "rgbaf16le",
    };
    let filters = format!("{}{filters},format=rgb24", tags(frame.colour));
    let mut ffmpeg = Command::new(tools().ffmpeg().expect("ffmpeg"))
        .args(["-v", "error", "-threads", "2", "-filter_threads", "2"])
        .args(["-f", "rawvideo", "-pix_fmt", format])
        .args(["-s", &format!("{}x{}", frame.size.0, frame.size.1)])
        .args(["-i", "-", "-vf", &filters, "-f", "rawvideo", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("ffmpeg runs");
    let pixels = packed(frame);
    let mut input = ffmpeg.stdin.take().expect("an input");
    let output = std::thread::scope(|scope| {
        scope.spawn(move || input.write_all(&pixels));
        ffmpeg.wait_with_output().expect("an output")
    });
    assert!(output.status.success(), "{filters}");
    assert_eq!(output.stdout.len(), (size.0 * size.1 * 3) as usize);
    output.stdout
}

fn tags(colour: Colour) -> String {
    let range = if colour.is_full_range { "pc" } else { "tv" };
    let matrix = match colour.matrix {
        1 => "bt709",
        5 | 6 => "smpte170m",
        9 => "bt2020nc",
        0 => "gbr",
        _ => "unknown",
    };
    format!("setparams=colorspace={matrix}:range={range},")
}

pub fn packed(frame: &Frame) -> Vec<u8> {
    let Pixels::Memory(planes) = &frame.pixels else {
        panic!("the pixels aren't in memory");
    };
    let mut bytes = Vec::new();
    for (plane, shape) in planes.iter().zip(frame.layout.planes(frame.size)) {
        for row in 0..shape.height as usize {
            bytes.extend(&plane.bytes[row * plane.stride..][..shape.row_bytes()]);
        }
    }
    bytes
}

#[derive(Debug)]
pub struct Likeness {
    pub ssim: f64,
    /// On a scale of 0 to 255.
    pub mean: f64,
}

/// Compares pixels of 4 bytes with others of `step`.
pub fn likeness(picture: &Picture, other: &[u8], step: usize) -> Likeness {
    let (width, height) = (picture.size.0 as usize, picture.size.1 as usize);
    let luma = |bytes: &[u8], step| Channel {
        width,
        height,
        values: bytes
            .chunks_exact(step)
            .map(|p| 0.2126 * f64::from(p[0]) + 0.7152 * f64::from(p[1]) + 0.0722 * f64::from(p[2]))
            .collect(),
    };
    let pairs = picture.rgba.as_chunks::<4>().0.iter();
    let pairs = pairs.zip(other.chunks_exact(step));
    let differences = pairs.flat_map(|(a, b)| (0..3).map(|i| f64::from(a[i].abs_diff(b[i]))));
    Likeness {
        ssim: ssim(&luma(&picture.rgba, 4), &luma(other, step)),
        mean: differences.sum::<f64>() / (width * height * 3) as f64,
    }
}

pub fn pixel(picture: &Picture, x: u32, y: u32) -> [u8; 4] {
    let at = ((y * picture.size.0 + x) * 4) as usize;
    picture.rgba[at..at + 4].try_into().expect("4 bytes")
}

/// A frame of one colour, with straight alpha.
pub fn flat(size: (u32, u32), rgba: [u8; 4]) -> Arc<Frame> {
    painted(size, |_, _| rgba)
}

pub fn painted(size: (u32, u32), colour: impl Fn(u32, u32) -> [u8; 4]) -> Arc<Frame> {
    let rows = (0..size.1).flat_map(|y| (0..size.0).map(move |x| (x, y)));
    let bytes: Vec<u8> = rows.flat_map(|(x, y)| colour(x, y)).collect();
    Arc::new(Frame {
        start: MediaTime::ZERO,
        end: MediaTime::ZERO,
        size,
        source_size: size,
        rotation: uncut_media::Rotation::None,
        layout: PixelLayout::Rgba8,
        colour: Colour::SRGB,
        mastering_peak: None,
        alpha: uncut_media::Alpha::Straight,
        pixels: Pixels::Memory(vec![uncut_media::Plane {
            bytes: bytes.into(),
            stride: size.0 as usize * 4,
        }]),
    })
}

/// The rows of a texture with 4 bytes per pixel, without padding.
pub fn texture_bytes(gpu: &Gpu, texture: &wgpu::Texture, size: (u32, u32)) -> Vec<u8> {
    let stride = (size.0 * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(stride * size.1),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    let to = wgpu::TexelCopyBufferInfo {
        buffer: &buffer,
        layout: wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(stride),
            rows_per_image: None,
        },
    };
    encoder.copy_texture_to_buffer(texture.as_image_copy(), to, texture.size());
    let copied = gpu.queue.submit([encoder.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    gpu.wait(Some(copied)).expect("a device");
    let mapped = buffer.slice(..).get_mapped_range().expect("mapped");
    let rows = mapped.chunks_exact(stride as usize);
    rows.flat_map(|row| &row[..size.0 as usize * 4])
        .copied()
        .collect()
}
