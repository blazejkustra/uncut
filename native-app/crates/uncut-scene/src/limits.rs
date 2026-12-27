//! How much one drawing may hold, so that a slip in a script can't stop the machine.

use kurbo::BezPath;

use crate::node::{Fill, MAX_STOPS, Node, Stroke};
use crate::resolve::{Scene, SceneError};
use crate::space::{Solid, Space};

const MOST_NODES: usize = 20_000;
const DEEPEST: usize = 64;
const MOST_BLURRED: usize = 32;
const MOST_LAYERS: usize = 64;
const MOST_PICTURES: usize = 64;
const MOST_FOOTAGE: usize = 16;
const FARTHEST: f64 = 100_000.0;
const WIDEST_BLUR: f64 = 200.0;
const LARGEST_LETTERS: f64 = 4000.0;
const LONGEST_TEXT: usize = 10_000;
const LONGEST_PATH: usize = 64 * 1024;
const MOST_SEGMENTS: usize = 10_000;
const MOST_PRIMITIVES: usize = 500_000;
const MOST_DASHES: usize = 16;
const MOST_REPEATS: f64 = 10_000.0;
const MOST_PIECES: usize = 5000;
const MOST_PIECES_TOGETHER: usize = 20_000;
const MOST_SPACES: usize = 8;
const MOST_LAMPS: usize = 8;
const MOST_TRIANGLES: usize = 2_000_000;

/// What one list has used so far.
#[derive(Default)]
pub(crate) struct Counts {
    nodes: usize,
    depth: usize,
    blurred: usize,
    layers: usize,
    pieces: usize,
    primitives: usize,
    spaces: usize,
    triangles: usize,
}

impl Scene {
    pub(crate) fn enter(&mut self, node: &Node) -> Result<(), SceneError> {
        self.counts.nodes += 1;
        self.counts.depth += 1;
        if self.counts.nodes > MOST_NODES {
            return Err(self.refuse(format!("a frame has at most {MOST_NODES} nodes")));
        }
        if self.counts.depth > DEEPEST {
            return Err(self.refuse(format!("groups go at most {DEEPEST} deep")));
        }
        self.check_numbers(node)?;
        self.check_blurs(node)
    }

    pub(crate) fn leave(&mut self) {
        self.counts.depth -= 1;
    }

    fn check_numbers(&self, node: &Node) -> Result<(), SceneError> {
        let tilt = node
            .tilt
            .map_or([0.0; 3], |tilt| [tilt.x, tilt.y, tilt.perspective]);
        let rest = [node.w.unwrap_or(0.0), node.h.unwrap_or(0.0), node.grow];
        let numbers = [
            node.x,
            node.y,
            node.rotate,
            node.skew_x,
            node.opacity,
            node.blur,
            node.backdrop_blur,
        ];
        let numbers = numbers.iter().chain(&rest).chain(&tilt);
        let mut numbers = numbers.chain(&node.anchor).chain(&node.scale);
        if numbers.clone().any(|number| !number.is_finite()) {
            return Err(self.refuse("every number has to be finite"));
        }
        if numbers.any(|number| number.abs() > FARTHEST) {
            return Err(self.refuse(format!("a number is beyond {FARTHEST}")));
        }
        if rest.iter().any(|length| *length < 0.0) {
            return Err(self.refuse("a size can't be below 0"));
        }
        if node.tilt.is_some_and(|tilt| tilt.perspective <= 0.0) {
            return Err(self.refuse("perspective has to be above 0"));
        }
        Ok(())
    }

    fn check_blurs(&mut self, node: &Node) -> Result<(), SceneError> {
        let shadow = node.shadow.map_or(0.0, |shadow| shadow.blur);
        let glow = node.glow.map_or(0.0, |glow| glow.blur);
        let blurs = [node.blur, node.backdrop_blur, shadow, glow];
        if let Some(wrong) = blurs
            .iter()
            .find(|blur| !(0.0..=WIDEST_BLUR).contains(*blur))
        {
            return Err(self.refuse(format!(
                "a blur of {wrong}: it goes from 0 to {WIDEST_BLUR}"
            )));
        }
        Ok(())
    }

    pub(crate) fn count_blur(&mut self) -> Result<(), SceneError> {
        self.counts.blurred += 1;
        if self.counts.blurred > MOST_BLURRED {
            let message = "blur, backdropBlur, glow and the shadow of anything but a box";
            return Err(self.refuse(format!("{message}: at most {MOST_BLURRED} in a frame")));
        }
        Ok(())
    }

    pub(crate) fn count_layer(&mut self) -> Result<(), SceneError> {
        self.counts.layers += 1;
        if self.counts.layers > MOST_LAYERS {
            let message = "nodes that are put together on their own (masks, blends, tilts, blurs)";
            return Err(self.refuse(format!("{message}: at most {MOST_LAYERS} in a frame")));
        }
        Ok(())
    }

    pub(crate) fn count_pieces(&mut self, count: usize) -> Result<(), SceneError> {
        self.counts.pieces += count;
        if count > MOST_PIECES {
            return Err(self.refuse(format!("at most {MOST_PIECES} pieces, not {count}")));
        }
        if self.counts.pieces > MOST_PIECES_TOGETHER {
            let most = MOST_PIECES_TOGETHER;
            return Err(self.refuse(format!("confetti and particles: at most {most} in a frame")));
        }
        self.count_primitives(count)
    }

    /// Letters, pieces and segments of paths.
    pub(crate) fn count_primitives(&mut self, count: usize) -> Result<(), SceneError> {
        self.counts.primitives += count;
        if self.counts.primitives > MOST_PRIMITIVES {
            let what = "letters, pieces and segments of paths";
            return Err(self.refuse(format!("{what}: at most {MOST_PRIMITIVES} in a frame")));
        }
        Ok(())
    }

    pub(crate) fn check_space(&mut self, space: &Space) -> Result<(), SceneError> {
        self.counts.spaces += 1;
        if self.counts.spaces > MOST_SPACES {
            return Err(self.refuse(format!("at most {MOST_SPACES} scene3d in a frame")));
        }
        if space.lamps.len() > MOST_LAMPS {
            return Err(self.refuse(format!("a scene3d has at most {MOST_LAMPS} lights")));
        }
        let camera = &space.camera;
        if !(1.0..=170.0).contains(&camera.fov) {
            return Err(self.refuse(format!("a fov of {}: it goes from 1 to 170", camera.fov)));
        }
        let lamps = space.lamps.iter().flat_map(|lamp| lamp.position);
        self.check_lengths(
            camera
                .position
                .into_iter()
                .chain(camera.target)
                .chain(lamps),
        )
    }

    pub(crate) fn enter_solid(&mut self, solid: &Solid, name: String) -> Result<(), SceneError> {
        self.path.push(name);
        self.counts.nodes += 1;
        self.counts.depth += 1;
        if self.counts.nodes > MOST_NODES {
            return Err(self.refuse(format!("a frame has at most {MOST_NODES} nodes")));
        }
        if self.counts.depth > DEEPEST {
            return Err(self.refuse(format!("groups go at most {DEEPEST} deep")));
        }
        let pose = &solid.pose;
        let numbers = [pose.position, pose.rotation, pose.scale];
        self.check_lengths(numbers.into_iter().flatten())
    }

    pub(crate) fn leave_solid(&mut self) {
        self.counts.depth -= 1;
        self.path.pop();
    }

    fn check_lengths(&self, mut numbers: impl Iterator<Item = f64>) -> Result<(), SceneError> {
        let is_wrong = |number: f64| !number.is_finite() || number.abs() > FARTHEST;
        if numbers.any(is_wrong) {
            return Err(self.refuse(format!("a number is beyond {FARTHEST}")));
        }
        Ok(())
    }

    pub(crate) fn count_triangles(&mut self, count: usize) -> Result<(), SceneError> {
        self.counts.triangles += count;
        if self.counts.triangles > MOST_TRIANGLES {
            return Err(self.refuse(format!(
                "solids: at most {MOST_TRIANGLES} triangles in a frame"
            )));
        }
        Ok(())
    }

    pub(crate) fn check_pictures(&self, count: usize, footage: usize) -> Result<(), SceneError> {
        if count > MOST_PICTURES {
            return Err(self.refuse(format!("at most {MOST_PICTURES} pictures in a frame")));
        }
        if footage > MOST_FOOTAGE {
            return Err(self.refuse(format!("at most {MOST_FOOTAGE} clips in a frame")));
        }
        Ok(())
    }

    pub(crate) fn check_fill(&self, fill: &Fill) -> Result<(), SceneError> {
        let (Fill::Linear { stops, .. } | Fill::Radial { stops, .. } | Fill::Conic { stops, .. }) =
            fill
        else {
            return Ok(());
        };
        if (1..=MAX_STOPS).contains(&stops.len()) {
            return Ok(());
        }
        let count = stops.len();
        Err(self.refuse(format!(
            "a gradient has 1 to {MAX_STOPS} stops, not {count}"
        )))
    }

    pub(crate) fn check_stroke(&self, stroke: &Stroke) -> Result<(), SceneError> {
        self.check_fill(&stroke.fill)?;
        if !(0.0..=FARTHEST).contains(&stroke.width) {
            return Err(self.refuse(format!("a stroke can't be {} wide", stroke.width)));
        }
        if stroke.dash.len() > MOST_DASHES {
            return Err(self.refuse(format!("a dash has at most {MOST_DASHES} lengths")));
        }
        let is_length = |length: &f64| length.is_finite() && *length >= 0.0;
        if !stroke.dash.iter().all(is_length) {
            return Err(self.refuse("the lengths of a dash are 0 or more"));
        }
        Ok(())
    }

    pub(crate) fn check_letters(&self, text: &str, size: f64) -> Result<(), SceneError> {
        if !(size > 0.0 && size <= LARGEST_LETTERS) {
            return Err(self.refuse(format!("a text of size {size}: at most {LARGEST_LETTERS}")));
        }
        if text.len() > LONGEST_TEXT && text.chars().count() > LONGEST_TEXT {
            return Err(self.refuse(format!("a text has at most {LONGEST_TEXT} letters")));
        }
        Ok(())
    }

    pub(crate) fn check_path(&self, data: &str) -> Result<(), SceneError> {
        if data.len() > LONGEST_PATH {
            return Err(self.refuse(format!("path data is at most {LONGEST_PATH} bytes")));
        }
        Ok(())
    }

    pub(crate) fn check_segments(&self, path: &BezPath) -> Result<(), SceneError> {
        let count = path.elements().len();
        if count > MOST_SEGMENTS + 1 {
            return Err(self.refuse(format!("a path has at most {MOST_SEGMENTS} segments")));
        }
        Ok(())
    }

    pub(crate) fn check_repeats(&self, dash: &[f64], length: f64) -> Result<(), SceneError> {
        if length > MOST_REPEATS * dash.iter().sum::<f64>() {
            let most = MOST_REPEATS;
            return Err(self.refuse(format!(
                "the dash is too short: at most {most} along a line"
            )));
        }
        Ok(())
    }
}
