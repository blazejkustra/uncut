//! One compositor for preview, export and thumbnails: a plan and its decoded frames become a
//! picture. It never knows who asked for it.

mod error;
mod gpu;
mod plan;
mod target;

pub use error::RenderError;
pub use gpu::Gpu;
pub use plan::{Content, FramePlan, FrameSet, Layer, LayerId, ShaderUse, Slot};
pub use target::{OutputPool, Picture, PlaneImporter, Planes, Presenter, Target};
