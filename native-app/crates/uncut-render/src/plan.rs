//! What one picture is made of, as plain data.

use std::sync::Arc;

use smallvec::SmallVec;
use uncut_core::clip_box::{ClipBox, Rect};
use uncut_core::effects::ClipEffects;
use uncut_core::moves::Motion;
use uncut_core::transition::TransitionEffect;
use uncut_media::{Frame, Matte};
use uncut_scene::DrawList;

/// Everything about one picture as plain data. The judge prints it.
#[derive(Clone, Debug)]
pub struct FramePlan {
    pub canvas: (u32, u32),
    /// Premultiplied encoded values. Alpha 0 for an export with a transparent background.
    pub background: [f32; 4],
    /// Bottom first.
    pub layers: Vec<Layer>,
}

#[derive(Clone, Debug)]
pub struct Layer {
    pub item: String,
    pub content: Content,
    /// `None` is the whole canvas.
    pub clip_box: Option<ClipBox>,
    /// The box without keys. Footage takes its size in whole pixels from this one, so that it keeps
    /// it while the box moves. `None` is the area of `clip_box`.
    pub resting_area: Option<Rect>,
    /// Everything that fades it but `motion.fade`. That of the box and of the cut is in it already.
    pub opacity: f64,
    pub motion: Motion,
    pub cut: TransitionEffect,
    pub effects: Option<Arc<ClipEffects>>,
    /// Boxes for `face_blur`, 0 to 1 in the picture. Already filtered by face id.
    pub faces: Vec<Rect>,
    /// What `cutout` keeps. Without one the whole picture stays.
    pub matte: Option<Arc<Matte>>,
    /// The clip's own WGSL effects, in list order.
    pub shaders: Vec<ShaderUse>,
    /// Frames and seconds from the item's start: grain counts frames, shake and shaders use seconds.
    pub local: f64,
    pub seconds: f64,
}

/// Checked source, and its parameters in the order of the definition.
#[derive(Clone, Debug, PartialEq)]
pub struct ShaderUse {
    pub wgsl: Arc<str>,
    pub params: Vec<[f32; 4]>,
}

#[derive(Clone, Debug)]
pub enum Content {
    /// Its frame is in the `FrameSet` under `Slot::Picture`.
    Footage,
    /// One list, or the sub-frames of motion blur, averaged with equal weight.
    Nodes(SmallVec<[Arc<DrawList>; 1]>),
    /// Premultiplied encoded values. A dip to a colour is one of these.
    Solid([f32; 4]),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LayerId {
    pub item: String,
    pub slot: Slot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Slot {
    Picture,
    /// Entry `picture` of `DrawList::pictures` of sub-frame `sample`.
    Node {
        sample: u16,
        picture: u16,
    },
}

/// The decoded pictures of one plan. A layer whose picture is missing isn't drawn.
#[derive(Clone, Default)]
pub struct FrameSet(pub SmallVec<[(LayerId, Arc<Frame>); 8]>);

impl FrameSet {
    pub fn get(&self, item: &str, slot: Slot) -> Option<&Arc<Frame>> {
        let mut frames = self.0.iter();
        let found = frames.find(|(id, _)| id.slot == slot && id.item == item);
        found.map(|(_, frame)| frame)
    }
}
