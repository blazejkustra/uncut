//! What `media_analyze` says of the loudness and the silences.

use serde_json::{Value, json};
use uncut_core::transcript::Stretch;

use super::shape::{Fields, Frames, Range, Toward};

/// So many silences in one answer.
const MOST_SILENCES: usize = 400;

pub(super) const NOTE: &str = "loudness: silences are where the sound stays below thresholdDb for at least minSeconds. start and end are project frames of the media (use them as in): start is the first silent frame, end the frame after the last, both inside the silence; startSeconds and endSeconds are media time. integratedLufs is the whole file's loudness (EBU R128; about −14 LUFS is usual for online video), loudnessRangeLu how much it varies, truePeakDbtp its loudest peak.";

pub(super) fn loudness(
    result: &Value,
    is_cached: bool,
    frames: Frames,
    range: Option<(Range, &Value)>,
) -> Value {
    let told = Fields::done(is_cached);
    if result["hasAudio"] != true {
        let note = "This media has no sound, so there's nothing to measure.";
        return told.with("hasAudio", false).with("note", note).into();
    }
    let silence = &result["silence"];
    let ranges = Stretch::list_from(&silence["ranges"]).unwrap_or_default();
    let silences: Vec<_> = ranges
        .iter()
        .map(|silence| {
            let start = frames.at(silence.start, Toward::Later);
            (start, frames.at(silence.end, Toward::Earlier))
        })
        .filter(|(start, end)| end > start)
        .filter(|(start, end)| {
            range.is_none_or(|(range, _)| *start < range.end && *end > range.start)
        })
        .collect();
    let count = silences.len();
    let shown = silences.iter().take(MOST_SILENCES);
    let shown: Value = shown
        .map(|(start, end)| json!({ "start": start, "end": end }))
        .collect();
    let truncated = (count > MOST_SILENCES)
        .then(|| format!("Only the first {MOST_SILENCES} of {count}; pass range for the rest."));
    let silences = Fields::new()
        .maybe("thresholdDb", silence.get("thresholdDb").cloned())
        .maybe("minSeconds", silence.get("minSeconds").cloned())
        .with("count", count)
        .maybe("range", range.map(|(_, asked)| asked.clone()))
        .with("ranges", shown)
        .maybe("truncated", truncated);
    told.with("hasAudio", true)
        .maybe("seconds", result.get("seconds").cloned())
        .with("integratedLufs", result["integratedLufs"].clone())
        .with("loudnessRangeLu", result["loudnessRangeLu"].clone())
        .with("truePeakDbtp", result["truePeakDbtp"].clone())
        .with("silence", silences)
        .into()
}
