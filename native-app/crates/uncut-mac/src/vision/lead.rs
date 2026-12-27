use std::ops::Range;
use std::path::Path;

use objc2::rc::Retained;
use objc2_vision::{
    VNDetectFaceRectanglesRequest, VNDetectHumanRectanglesRequest,
    VNGenerateAttentionBasedSaliencyImageRequest, VNRequest,
};
use uncut_analysis::vision::{SeenFiles, write_leads};
use uncut_core::clip_box::Rect;
use uncut_core::vision::{STEP_SECONDS, Sight, lead_of};
use uncut_media::MediaError;
use uncut_media::tools::Tools;

use super::faces::faces_of;
use super::{Seen, all_of, each_frame, from_vision};

/// A camera moves slowly, so it is enough to look this often.
const EVERY: f64 = 0.1;

/// Looks for whoever a camera would follow in these steps.
pub fn find_leads(
    tools: &Tools,
    files: &SeenFiles,
    path: &Path,
    steps: Range<u32>,
    tell: &mut dyn FnMut(f64),
) -> Result<(), MediaError> {
    let looker = Looker::new();
    let mut sights: Vec<Sight> = Vec::new();
    let seconds = |step: u32| f64::from(step) * STEP_SECONDS;
    let range = (seconds(steps.start), seconds(steps.end));
    each_frame(tools, path, range, &mut |seen| {
        let is_due = sights
            .last()
            .is_none_or(|last| seen.seconds() - last.seconds >= EVERY - 1e-3);
        if is_due {
            sights.push(looker.look_at(seen)?);
            tell(seen.seconds());
        }
        Ok(true)
    })?;
    let leads = lead_of(&sights);
    files.publish(&files.leads(&steps), |to| write_leads(to, &leads))?;
    Ok(())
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
        seen.ask(&[&self.faces as &VNRequest, &self.people as &VNRequest])?;
        let faces = faces_of(&self.faces);
        // SAFETY: the request was performed.
        let people = all_of(unsafe { self.people.results() });
        // SAFETY: as above.
        let people = people
            .iter()
            .map(|person| from_vision(unsafe { person.boundingBox() }));
        let people: Vec<_> = people.flatten().collect();
        let is_empty = faces.is_empty() && people.is_empty();
        Ok(Sight {
            seconds: seen.seconds(),
            faces,
            people,
            salient: is_empty
                .then(|| self.salient_in(seen))
                .transpose()?
                .flatten(),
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
