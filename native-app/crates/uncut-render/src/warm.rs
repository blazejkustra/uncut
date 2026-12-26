//! A picture nobody sees, drawn once so that the first one that is seen comes at once: the system
//! compiles a program for the GPU when it is first used, a few tenths of a second for all of them.

use std::sync::Arc;

use smallvec::{SmallVec, smallvec};
use uncut_core::clip_box::Rect;
use uncut_core::moves::Motion;
use uncut_core::transition::TransitionEffect;
use uncut_media::{Alpha, Colour, Frame, MediaTime, PixelLayout, Pixels, Plane, Rotation};
use uncut_scene::kurbo::{self, Affine};
use uncut_scene::{Color, Command, DrawList, Fill, Geometry, ItemFrame, Paint};
use wgpu::{TextureFormat, TextureUsages};

use crate::textures::Sheet;
use crate::{Compositor, Content, FramePlan, FrameSet, Layer, LayerId, RenderError, Slot, Target};

const SIDE: u32 = 64;
const WHITE: Color = Color([1.0; 4]);
const BLUR_PERCENT: f64 = 10.0;

impl Compositor {
    /// Readies the programs of footage, drawings and blurs for targets of this format. Blocks, so an
    /// app that starts does it on a thread of its own and takes the compositor from there.
    pub fn warm_up(&mut self, format: TextureFormat) -> Result<(), RenderError> {
        let size = (SIDE, SIDE);
        let gpu = Arc::clone(self.gpu());
        let screen = Sheet::new(&gpu.device, size, format, TextureUsages::RENDER_ATTACHMENT);
        let target = Target {
            view: &screen.view,
            format,
            size,
            picture: canvas(),
            letterbox: [0.0; 4],
        };
        let submission = self.compose(&plan(), &frames(), &target)?;
        gpu.wait(Some(submission))?;
        self.settle();
        Ok(())
    }
}

fn canvas() -> Rect {
    Rect {
        x: 0.0,
        y: 0.0,
        w: SIDE.into(),
        h: SIDE.into(),
    }
}

fn plan() -> FramePlan {
    let drawing = Arc::new(drawing());
    FramePlan {
        canvas: (SIDE, SIDE),
        background: [0.0, 0.0, 0.0, 1.0],
        layers: vec![
            layer("footage", Content::Footage),
            layer("drawing", Content::Nodes(smallvec![Arc::clone(&drawing)])),
            layer(
                "moving",
                Content::Nodes(smallvec![Arc::clone(&drawing), drawing]),
            ),
        ],
    }
}

fn layer(item: &str, content: Content) -> Layer {
    Layer {
        item: item.to_owned(),
        content,
        clip_box: None,
        resting_area: None,
        opacity: 1.0,
        motion: Motion {
            blur: Some(BLUR_PERCENT),
            ..Motion::default()
        },
        cut: TransitionEffect::default(),
        effects: None,
        faces: Vec::new(),
        shaders: Vec::new(),
        local: 0.0,
        seconds: 0.0,
    }
}

fn drawing() -> DrawList {
    let side = f64::from(SIDE);
    let area = kurbo::Rect::new(0.0, 0.0, side, side);
    let gradient = Fill::Linear {
        angle: 0.0,
        stops: vec![(0.0, WHITE), (1.0, Color::TRANSPARENT)],
    };
    let commands = [Fill::Solid(WHITE), gradient].map(|fill| Command::Fill {
        geometry: Geometry::Rounded(area, [side / 4.0; 4]),
        place: Affine::IDENTITY,
        paint: Paint { fill, area },
    });
    DrawList {
        digest: 0,
        pictures: Vec::new(),
        commands: commands.into(),
        frame: ItemFrame {
            size: [side; 2],
            place: Affine::IDENTITY,
        },
    }
}

fn frames() -> FrameSet {
    let layout = PixelLayout::I420;
    let size = (SIDE, SIDE);
    let planes = layout.planes(size).into_iter().map(|shape| Plane {
        bytes: vec![128; shape.bytes() as usize].into(),
        stride: shape.row_bytes(),
    });
    let frame = Frame {
        start: MediaTime::ZERO,
        end: MediaTime::FOREVER,
        size,
        source_size: size,
        rotation: Rotation::None,
        layout,
        colour: Colour::default(),
        mastering_peak: None,
        alpha: Alpha::Opaque,
        pixels: Pixels::Memory(planes.collect()),
    };
    let id = LayerId {
        item: "footage".to_owned(),
        slot: Slot::Picture,
    };
    FrameSet(SmallVec::from_iter([(id, Arc::new(frame))]))
}
