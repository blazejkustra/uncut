use std::ops::Range;
use std::path::Path;

use objc2::rc::Retained;
use objc2_vision::{
    VNDetectFaceRectanglesRequest, VNDetectHumanRectanglesRequest,
    VNGenerateAttentionBasedSaliencyImageRequest, VNRequest,
};
use uncut_analysis::vision::{SeenFiles, write_leads, write_people};
use uncut_core::clip_box::Rect;
use uncut_core::vision::{STEP_SECONDS, Sight, lead_of};
use uncut_media::MediaError;
use uncut_media::tools::Tools;

use super::faces::faces_of;
use super::{Seen, all_of, each_frame, from_vision};

/// A camera moves slowly, so it is enough to look this often.
const EVERY: f64 = 0.1;
/// It is enough to know who is there and whether they walk.
const EVERY_FOR_PEOPLE: f64 = 0.25;

/// Looks for whoever a camera would follow in these steps.
pub fn find_leads(
    tools: &Tools,
    files: &SeenFiles,
    path: &Path,
    steps: Range<u32>,
    tell: &mut dyn FnMut(f64),
) -> Result<(), MediaError> {
    let looker = Looker::new();
    let look = |seen: &Seen| looker.look_at(seen);
    let leads = lead_of(&sights_in(tools, path, &steps, EVERY, &look, tell)?);
    files.publish(&files.leads(&steps), |to| write_leads(to, &leads))?;
    Ok(())
}

/// Looks for all people in these steps.
pub fn find_people(
    tools: &Tools,
    files: &SeenFiles,
    path: &Path,
    steps: Range<u32>,
    tell: &mut dyn FnMut(f64),
) -> Result<(), MediaError> {
    let looker = Looker::new();
    let look = |seen: &Seen| looker.people_in(seen);
    let sights = sights_in(tools, path, &steps, EVERY_FOR_PEOPLE, &look, tell)?;
    files.publish(&files.people(&steps), |to| write_people(to, &sights))?;
    Ok(())
}

fn sights_in(
    tools: &Tools,
    path: &Path,
    steps: &Range<u32>,
    every: f64,
    look: &dyn Fn(&Seen) -> Result<Sight, MediaError>,
    tell: &mut dyn FnMut(f64),
) -> Result<Vec<Sight>, MediaError> {
    let mut sights: Vec<Sight> = Vec::new();
    let seconds = |step: u32| f64::from(step) * STEP_SECONDS;
    let range = (seconds(steps.start), seconds(steps.end));
    each_frame(tools, path, range, &mut |seen| {
        let is_due = sights
            .last()
            .is_none_or(|last| seen.seconds() - last.seconds >= every - 1e-3);
        if is_due {
            sights.push(look(seen)?);
            tell(seen.seconds());
        }
        Ok(true)
    })?;
    Ok(sights)
}

struct Looker {
    faces: Retained<VNDetectFaceRectanglesRequest>,
    people: Retained<VNDetectHumanRectanglesRequest>,
    salient: Retained<VNGenerateAttentionBasedSaliencyImageRequest>,
}

impl Looker {
    fn new() -> Self {
        // SAFETY: plain objects without arguments.
        unsafe {
            Self {
                faces: VNDetectFaceRectanglesRequest::new(),
                people: VNDetectHumanRectanglesRequest::new(),
                salient: VNGenerateAttentionBasedSaliencyImageRequest::new(),
            }
        }
    }

    fn look_at(&self, seen: &Seen) -> Result<Sight, MediaError> {
        let sight = self.people_in(seen)?;
        let is_empty = sight.faces.is_empty() && sight.people.is_empty();
        let salient = is_empty.then(|| self.salient_in(seen)).transpose()?;
        Ok(Sight {
            salient: salient.flatten(),
            ..sight
        })
    }

    fn people_in(&self, seen: &Seen) -> Result<Sight, MediaError> {
        seen.ask(&[&self.faces as &VNRequest, &self.people as &VNRequest])?;
        let faces = faces_of(&self.faces);
        // SAFETY: the request was performed.
        let people = all_of(unsafe { self.people.results() });
        // SAFETY: as above.
        let people = people
            .iter()
            .map(|person| from_vision(unsafe { person.boundingBox() }));
        Ok(Sight {
            seconds: seen.seconds(),
            faces,
            people: people.flatten().collect(),
            salient: None,
        })
    }

    fn salient_in(&self, seen: &Seen) -> Result<Option<Rect>, MediaError> {
        seen.ask(&[&self.salient as &VNRequest])?;
        // SAFETY: the request was performed.
        let answers = all_of(unsafe { self.salient.results() });
        // SAFETY: as above.
        let objects = answers
            .iter()
            .flat_map(|answer| all_of(unsafe { answer.salientObjects() }));
        // SAFETY: as above.
        let areas = objects.filter_map(|object| from_vision(unsafe { object.boundingBox() }));
        Ok(areas.max_by(|one, other| (one.w * one.h).total_cmp(&(other.w * other.h))))
    }
}
