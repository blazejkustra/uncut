//! A picture nobody sees, drawn once so that the first one that is seen comes at once: the system
//! compiles a program for the GPU when it is first used, a few tenths of a second for all of them.

use std::sync::Arc;

use smallvec::{SmallVec, smallvec};
use uncut_core::clip_box::Rect;
use uncut_core::effects::{BlendMode, ClipEffects, Glow, Vignette};
use uncut_core::moves::Motion;
use uncut_core::transition::TransitionEffect;
use uncut_media::{Alpha, Colour, Frame, MediaTime, PixelLayout, Pixels, Plane, Rotation};
use wgpu::{TextureFormat, TextureUsages};

use crate::textures::Sheet;
use crate::warm_drawings::drawings;
use crate::{Compositor, Content, FramePlan, FrameSet, Layer, LayerId, RenderError, Slot, Target};

const SIDE: u32 = 64;
const FOOTAGE: &str = "footage";
const BLUR_PERCENT: f64 = 10.0;

impl Compositor {
    /// Readies the programs of footage, effects, drawings and blurs for targets of this format. Blocks, so an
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
    let drawn: Vec<_> = drawings(SIDE.into()).map(Arc::new).collect();
    let moving = Content::Nodes(drawn.iter().take(2).cloned().collect());
    let mut layers = vec![layer(FOOTAGE, Content::Footage), layer("moving", moving)];
    layers.extend(drawn.into_iter().map(|drawing| Layer {
        motion: Motion::default(),
        ..layer("drawing", Content::Nodes(smallvec![drawing]))
    }));
    layers.extend(effects().map(|effects| Layer {
        motion: Motion::default(),
        effects: Some(Arc::new(effects)),
        ..layer(FOOTAGE, Content::Footage)
    }));
    FramePlan {
        canvas: (SIDE, SIDE),
        background: [0.0, 0.0, 0.0, 1.0],
        layers,
    }
}

/// Together they use every program and every way to mix with what lies beneath.
fn effects() -> impl Iterator<Item = ClipEffects> {
    let vignette = Some(Vignette {
        amount: 0.5,
        size: 0.5,
    });
    let around = ClipEffects {
        pixelate: Some(4.0),
        glow: Some(Glow {
            amount: 0.5,
            threshold: 0.2,
            radius: 4.0,
        }),
        blur: Some(2.0),
        ..ClipEffects::default()
    };
    let mixes = [BlendMode::Screen, BlendMode::Multiply, BlendMode::Overlay];
    let alone = mixes.map(|blend| ClipEffects {
        blend,
        vignette,
        ..ClipEffects::default()
    });
    let with_neighbours = mixes.map(|blend| ClipEffects {
        blend,
        ..around.clone()
    });
    let normal = [
        ClipEffects {
            vignette,
            ..ClipEffects::default()
        },
        around,
    ];
    normal.into_iter().chain(alone).chain(with_neighbours)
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
        matte: None,
        shaders: Vec::new(),
        local: 0.0,
        seconds: 0.0,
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
        item: FOOTAGE.to_owned(),
        slot: Slot::Picture,
    };
    FrameSet(SmallVec::from_iter([(id, Arc::new(frame))]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::passes::Program;
    use crate::upload_importer;

    #[test]
    fn a_warm_compositor_has_every_program_of_a_graphic() {
        let gpu = crate::Gpu::new().expect("a GPU");
        let mut compositor = Compositor::new(gpu, upload_importer()).expect("a compositor");
        compositor.warm_up(TextureFormat::Bgra8Unorm).expect("warm");
        let missing = [
            Program::Gradient,
            Program::Halve,
            Program::Blur,
            Program::Grow,
            Program::Mask,
            Program::Dress,
            Program::Mix,
            Program::Tilt,
            Program::Lay,
        ]
        .into_iter()
        .filter(|program| !compositor.has_ready(*program));
        assert_eq!(missing.collect::<Vec<_>>(), []);
        assert!(compositor.has_ready_solids());
    }
}
