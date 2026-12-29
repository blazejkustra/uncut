//! Pictures made of drawing nodes alone, such as the captions of a contact sheet.

use smallvec::smallvec;
use uncut_core::moves::Motion;
use uncut_core::transition::TransitionEffect;
use uncut_render::{Compositor, Content, FramePlan, FrameSet, Layer, Picture};
use uncut_scene::{Color, Fonts, Node, Resolver};

use crate::{EngineError, Platform};

/// Draws with the fonts that Uncut brings along. One per thread.
pub struct Sketcher {
    compositor: Compositor,
    resolver: Resolver,
}

impl Sketcher {
    pub fn new(platform: Platform) -> Result<Self, EngineError> {
        let importer = (platform.importer)()?;
        Ok(Self {
            compositor: Compositor::new(platform.gpu, importer)?,
            resolver: Resolver::new(Fonts::load(&[])),
        })
    }

    pub fn draw(
        &mut self,
        nodes: &[Node],
        background: Color,
        size: (u32, u32),
    ) -> Result<Picture, EngineError> {
        let refused = |error: uncut_scene::SceneError| EngineError::Refused(error.to_string());
        let list = self.resolver.resolve(nodes, size).map_err(refused)?;
        let plan = FramePlan {
            canvas: size,
            background: background.premultiplied(),
            layers: vec![Layer {
                item: String::new(),
                content: Content::Nodes(smallvec![list]),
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
            }],
        };
        Ok(self
            .compositor
            .read_back(&plan, &FrameSet::default(), size)?)
    }
}
