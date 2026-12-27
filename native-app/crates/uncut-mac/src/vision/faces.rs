use std::ops::Range;
use std::path::Path;

use objc2::AllocAnyThread;
use objc2::rc::Retained;
use objc2_vision::{
    VNDetectFaceRectanglesRequest, VNDetectedObjectObservation, VNRequest, VNRequestTrackingLevel,
    VNSequenceRequestHandler, VNTrackObjectRequest,
};
use uncut_analysis::vision::{SeenFiles, write_faces};
use uncut_core::clip_box::Rect;
use uncut_core::vision::{Face, Faces, STEP_SECONDS};
use uncut_media::MediaError;
use uncut_media::tools::Tools;

use super::{Seen, all_of, each_frame, from_vision, sequence, to_vision};

/// Overlaps, as shares of both boxes together: from here on it is the same face, and below that the
/// tracker has drifted off it.
const SAME_FACE: f64 = 0.3;
const DRIFTED: f64 = 0.6;
/// Frames that the tracker carries a face which isn't found, and how sure it has to be.
const MOST_MISSED: u32 = 15;
const LEAST_SURE: f32 = 0.5;

/// Looks for the faces in these steps, and keeps where each is on every frame.
pub fn find_faces(
    tools: &Tools,
    files: &SeenFiles,
    path: &Path,
    steps: Range<u32>,
    tell: &mut dyn FnMut(f64),
) -> Result<(), MediaError> {
    let seconds = |step: u32| f64::from(step) * STEP_SECONDS;
    let mut finder = Finder::new();
    let range = (seconds(steps.start), seconds(steps.end));
    each_frame(tools, path, range, &mut |seen| {
        finder.look_at(seen)?;
        tell(seen.seconds());
        Ok(true)
    })?;
    files.publish(&files.faces(&steps), |to| write_faces(to, &finder.found))?;
    Ok(())
}

pub(super) struct Followed {
    pub request: Retained<VNTrackObjectRequest>,
}

impl Followed {
    pub fn new(area: Rect) -> Self {
        // SAFETY: plain objects, told values that their classes name.
        let request = unsafe {
            let at = VNDetectedObjectObservation::observationWithBoundingBox(to_vision(area));
            let request = VNTrackObjectRequest::initWithDetectedObjectObservation(
                VNTrackObjectRequest::alloc(),
                &at,
            );
            request.setTrackingLevel(VNRequestTrackingLevel::Accurate);
            request
        };
        Self { request }
    }

    /// Where it is on the frame that was asked about last, and how sure that is. The next frame is
    /// searched from there.
    pub fn go_on(&self) -> Option<(Rect, f32)> {
        let request: &VNRequest = &self.request;
        // SAFETY: the request was performed.
        let first = unsafe { request.results() }?.firstObject()?;
        let seen = first.downcast::<VNDetectedObjectObservation>().ok()?;
        // SAFETY: as above, and the observation is the request's own.
        let (area, sure) = unsafe {
            self.request.setInputObservation(&seen);
            (seen.boundingBox(), seen.confidence())
        };
        Some((from_vision(area)?, sure))
    }

    /// Vision keeps a tracker alive, and only a few of them, until it has seen its last frame.
    pub fn end(&self, seen: &Seen, sequence: &VNSequenceRequestHandler) {
        // SAFETY: a plain setter.
        unsafe { self.request.setLastFrame(true) };
        let _ = seen.ask_next(sequence, &[&self.request as &VNRequest]);
    }
}

struct Known {
    /// Its place among those that were found.
    place: usize,
    area: Rect,
    sure: f32,
    missed: u32,
    tracker: Followed,
}

struct Finder {
    detect: Retained<VNDetectFaceRectanglesRequest>,
    sequence: Retained<VNSequenceRequestHandler>,
    known: Vec<Known>,
    found: Faces,
}

impl Finder {
    fn new() -> Self {
        Self {
            // SAFETY: a plain object without arguments.
            detect: unsafe { VNDetectFaceRectanglesRequest::new() },
            sequence: sequence(),
            known: Vec::new(),
            found: Faces::default(),
        }
    }

    fn look_at(&mut self, seen: &Seen) -> Result<(), MediaError> {
        for known in &mut self.known {
            let asked = seen.ask_next(&self.sequence, &[&known.tracker.request as &VNRequest]);
            match asked.ok().and_then(|()| known.tracker.go_on()) {
                Some((area, sure)) => (known.area, known.sure) = (area, sure),
                None => known.sure = 0.0,
            }
        }
        seen.ask(&[&self.detect as &VNRequest])?;
        let mut areas = faces_of(&self.detect);
        let mut missing: Vec<usize> = (0..self.known.len()).collect();
        while let Some((face, known)) = self.best_pair(&areas, &missing) {
            let area = areas.swap_remove(face);
            let known = missing.swap_remove(known);
            self.found_again(known, area, seen);
        }
        for known in missing {
            self.known[known].missed += 1;
        }
        let sequence = &self.sequence;
        self.known.retain(|known| {
            let is_gone = known.missed > MOST_MISSED || known.missed > 0 && known.sure < LEAST_SURE;
            if is_gone {
                known.tracker.end(seen, sequence);
            }
            !is_gone
        });
        for area in areas {
            self.known.push(Known {
                place: self.found.faces.len(),
                area,
                sure: 1.0,
                missed: 0,
                tracker: Followed::new(area),
            });
            self.found.faces.push(Face {
                id: self.found.faces.len() as u32 + 1,
                frames: Vec::new(),
                boxes: Vec::new(),
            });
        }
        let frame = self.found.times.len();
        self.found.times.push(seen.seconds());
        for known in &self.known {
            let face = &mut self.found.faces[known.place];
            face.frames.push(frame);
            face.boxes.push(known.area);
        }
        Ok(())
    }

    /// The face and the known one that lie on each other most.
    fn best_pair(&self, areas: &[Rect], missing: &[usize]) -> Option<(usize, usize)> {
        let pairs = areas.iter().enumerate().flat_map(|(face, area)| {
            let known = missing.iter().enumerate();
            known.map(move |(at, known)| (shared(*area, self.known[*known].area), (face, at)))
        });
        let best = pairs.max_by(|one, other| one.0.total_cmp(&other.0));
        best.filter(|(share, _)| *share >= SAME_FACE)
            .map(|(_, pair)| pair)
    }

    fn found_again(&mut self, known: usize, area: Rect, seen: &Seen) {
        let known = &mut self.known[known];
        if shared(known.area, area) < DRIFTED {
            known.tracker.end(seen, &self.sequence);
            known.tracker = Followed::new(area);
        }
        known.area = area;
        known.sure = 1.0;
        known.missed = 0;
    }
}

pub(super) fn faces_of(detect: &VNDetectFaceRectanglesRequest) -> Vec<Rect> {
    // SAFETY: the request was performed.
    let faces = all_of(unsafe { detect.results() });
    // SAFETY: as above.
    let areas = faces
        .iter()
        .map(|face| from_vision(unsafe { face.boundingBox() }));
    areas.flatten().collect()
}

fn shared(one: Rect, other: Rect) -> f64 {
    let w = (one.x + one.w).min(other.x + other.w) - one.x.max(other.x);
    let h = (one.y + one.h).min(other.y + other.h) - one.y.max(other.y);
    if w <= 0.0 || h <= 0.0 {
        return 0.0;
    }
    w * h / (one.w * one.h + other.w * other.h - w * h)
}
