use crate::node::Node;

/// A component that a graphic asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ComponentUse<'a> {
    pub kind: &'a str,
    /// A JSON object.
    pub props: &'a str,
    /// Since the component's start.
    pub seconds: f64,
    pub duration: f64,
    /// Without a side, the component's own.
    pub size: [Option<f64>; 2],
}

/// The component in its box, from the box's top left corner.
#[derive(Clone, Debug, PartialEq)]
pub struct ComponentDrawing {
    pub node: Node,
    pub size: [f64; 2],
}

/// Whoever knows the components. Scripts reach them through it.
pub trait ComponentSource {
    /// Refuses with what is wrong, in words for the script's author.
    fn component(&self, wanted: &ComponentUse) -> Result<ComponentDrawing, String>;
}
