use serde_json::{Map, Value};
use uncut_model::Id;
use uncut_protocol::Answer;

use super::Edit;

/// What a scene script does when it is run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GraphicReport {
    /// Why it can't be drawn.
    pub problem: Option<String>,
    /// Fonts that it asks for and that aren't there.
    pub missing_fonts: Vec<String>,
    /// Its parts that come and go on the timeline.
    pub elements: Vec<String>,
}

/// Runs the scripts of graphics. A refusal's message is for the agent.
pub trait GraphicChecker: Send + Sync {
    /// Draws a file of `graphics/` at several moments without showing it. The same moment has to
    /// come out the same twice.
    fn check(&self, edit: Edit, file: String) -> Answer<GraphicReport>;
    /// Those of the families that no graphic could be set in.
    fn missing_fonts(&self, edit: Edit, families: Vec<String>) -> Answer<Vec<String>>;
    /// As `graphic_elements` answers.
    fn elements(&self, edit: Edit, item: Id) -> Answer<Value>;
    /// The op that changes elements as `graphic_element_edit` is asked to.
    fn change_elements(
        &self,
        edit: Edit,
        item: Id,
        changes: Vec<Map<String, Value>>,
    ) -> Answer<Value>;
}
