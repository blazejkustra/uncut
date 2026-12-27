//! One compositor for preview, export and thumbnails: a plan and its decoded frames become a
//! picture. It never knows who asked for it.

mod baselines;
mod colour;
mod compositor;
mod cover;
mod drawings;
mod effects;
mod error;
mod footage;
mod gpu;
mod ground;
mod imports;
mod painter;
mod passes;
mod plan;
mod programs;
mod readback;
mod shaded;
mod space;
mod target;
mod textures;
mod tone;
mod turned;
mod upload;
mod warm;
mod warm_drawings;
mod workshop;

pub use compositor::Compositor;
pub use drawings::drawing_decoders;
pub use error::RenderError;
pub use gpu::Gpu;
pub use plan::{Content, FramePlan, FrameSet, Layer, LayerId, ShaderUse, Slot};
pub use programs::{check_effect_shader, check_node_shader};
pub use readback::readback_pool;
pub use target::{OutputPool, Picture, PlaneImporter, Planes, Presenter, Target};
pub use upload::{plane_formats, upload_importer};
