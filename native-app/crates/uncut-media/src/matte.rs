use std::sync::Arc;

/// How much of each pixel of a frame stays when its background goes, from 0 to 255, row by row and
/// upright. It covers the whole frame, whatever its own size is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Matte {
    pub size: (u32, u32),
    pub alpha: Arc<[u8]>,
}
