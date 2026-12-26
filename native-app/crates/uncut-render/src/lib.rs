//! One compositor for preview, export and thumbnails: a plan and its decoded frames become a
//! picture. It never knows who asked for it.

mod colour;
mod compositor;
mod cover;
mod error;
mod footage;
mod gpu;
mod imports;
mod painter;
mod passes;
mod plan;
mod readback;
mod target;
mod textures;
mod tone;
mod upload;
mod workshop;

pub use compositor::Compositor;
pub use error::RenderError;
pub use gpu::Gpu;
pub use plan::{Content, FramePlan, FrameSet, Layer, LayerId, ShaderUse, Slot};
pub use readback::readback_pool;
pub use target::{OutputPool, Picture, PlaneImporter, Planes, Presenter, Target};
pub use upload::{plane_formats, upload_importer};
