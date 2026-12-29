pub(crate) mod brand;
pub(crate) mod canvas;
pub(crate) mod fonts;
pub(crate) mod framing;
pub(crate) mod layout;
pub(crate) mod motion;
pub(crate) mod sound;
pub(crate) mod text;

use crate::check::Finding;
use crate::evidence::Missing;

/// What one rule has to say.
#[derive(Default)]
pub(crate) struct Findings {
    pub found: Vec<Finding>,
    /// What it needed and nobody knew.
    pub missing: Vec<Missing>,
}

impl Findings {
    pub fn add(&mut self, finding: Finding) {
        self.found.push(finding);
    }

    pub fn miss(&mut self, missing: Missing) {
        if !self.missing.contains(&missing) {
            self.missing.push(missing);
        }
    }
}
