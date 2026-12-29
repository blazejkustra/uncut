use std::path::Path;

use objc2_vision::VNRequest;
use uncut_core::plan::{Mark, TrackedFrame};
use uncut_media::MediaError;
use uncut_media::tools::Tools;

use super::faces::Followed;
use super::{each_frame, sequence};

/// Less sure than this, the object is lost.
const LOST: f32 = 0.3;

/// Follows what is in the box until the end, or until it is lost.
pub fn follow_object(
    tools: &Tools,
    path: &Path,
    mark: &Mark,
    tell: &mut dyn FnMut(f64),
) -> Result<Vec<TrackedFrame>, MediaError> {
    let sequence = sequence();
    let object = Followed::new(mark.area);
    let mut frames: Vec<TrackedFrame> = Vec::new();
    each_frame(tools, path, (mark.start, mark.end), &mut |seen| {
        seen.ask_next(&sequence, &[&object.request as &VNRequest])?;
        let found = object.go_on().filter(|(_, sure)| *sure >= LOST);
        let area = if frames.is_empty() {
            Some(mark.area)
        } else {
            found.map(|(area, _)| area)
        };
        frames.push(TrackedFrame {
            seconds: seen.seconds(),
            area,
        });
        tell(seen.seconds());
        Ok(area.is_some())
    })?;
    Ok(frames)
}
