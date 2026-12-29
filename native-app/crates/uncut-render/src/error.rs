#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RenderError {
    #[error("no graphics processor can be used: {0}")]
    NoAdapter(String),
    #[error("the graphics processor went away")]
    DeviceLost,
    #[error("{0}")]
    Unsupported(String),
    #[error("the effect on {item} can't be drawn: {message}")]
    Shader { item: String, message: String },
}
