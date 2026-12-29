//! A project made with "Match first clip" takes the size and the rate of its first video.

use std::fs;
use std::path::{Path, PathBuf};

use uncut_media::MediaKind;
use uncut_media::probe::Probe;
use uncut_model::{Canvas, Project};
use uncut_store::format_note;

const RATES: [f64; 8] = [23.976, 24.0, 25.0, 29.97, 30.0, 50.0, 59.94, 60.0];
const SAME_RATE: f64 = 0.05;

fn marker(folder: &Path) -> PathBuf {
    folder.join(".cache").join("match-first-clip")
}

/// Whether nobody chose a format for the project yet. The note of older versions is empty.
pub(super) fn is_pending(folder: &Path, project: &Project) -> bool {
    let note = fs::read_to_string(marker(folder));
    note.is_ok_and(|note| note.is_empty() || note == format_note(&project.canvas))
}

/// After a match. The note names the format before it, so undoing the match makes it valid again.
/// An empty one can't tell and goes.
pub(super) fn settle(folder: &Path) {
    let marker = marker(folder);
    if fs::read_to_string(&marker).is_ok_and(|note| note.is_empty()) {
        let _ = fs::remove_file(marker);
    }
}

/// The canvas the first of these videos asks for. Nothing when the project has a video already,
/// has something on its timeline, or needn't change.
pub(super) fn matched<'a>(
    project: &Project,
    probes: impl IntoIterator<Item = &'a Probe>,
) -> Option<Canvas> {
    let has_video = project
        .media
        .iter()
        .any(|media| media.kind == MediaKind::Video);
    let is_empty = project.tracks.iter().all(|track| track.items.is_empty());
    if has_video || !is_empty {
        return None;
    }
    let mut probes = probes.into_iter();
    let (width, height, fps) = probes.find_map(shown_size)?;
    let now = &project.canvas;
    let next = Canvas {
        width: even_side(width),
        height: even_side(height),
        fps: fps.and_then(nearest_rate).unwrap_or(now.fps),
        ..now.clone()
    };
    let is_same = next.width == now.width && next.height == now.height && next.fps == now.fps;
    (!is_same).then_some(next)
}

fn shown_size(probe: &Probe) -> Option<(u32, u32, Option<f64>)> {
    let width = probe.width.filter(|width| *width > 0)?;
    let height = probe.height.filter(|height| *height > 0)?;
    if probe.kind != MediaKind::Video {
        return None;
    }
    let is_turned = matches!(probe.rotation, Some(90 | 270));
    let (width, height) = if is_turned {
        (height, width)
    } else {
        (width, height)
    };
    Some((width, height, probe.fps_value))
}

fn even_side(side: u32) -> f64 {
    let even = side.div_ceil(2) * 2;
    f64::from(even.clamp(16, 8192))
}

fn nearest_rate(fps: f64) -> Option<f64> {
    let distance = |rate: &f64| (rate - fps).abs();
    RATES
        .into_iter()
        .filter(|rate| distance(rate) <= SAME_RATE)
        .min_by(|one, other| distance(one).total_cmp(&distance(other)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates_of_cameras_become_rates_of_projects() {
        assert_eq!(nearest_rate(30000.0 / 1001.0), Some(29.97));
        assert_eq!(nearest_rate(23.98), Some(23.976));
        assert_eq!(nearest_rate(30.0), Some(30.0));
        assert_eq!(nearest_rate(120.0), None);
    }

    #[test]
    fn sides_are_even_and_within_limits() {
        assert_eq!(even_side(1081), 1082.0);
        assert_eq!(even_side(3), 16.0);
        assert_eq!(even_side(9000), 8192.0);
    }
}
