//! The bar over the app's icon in the Dock while exports of any window run.

use gpui::{App, Global};
use uncut_protocol::ExportJob;

use crate::app::host_of_app;
use crate::exports::{is_active, part_of};
use crate::routing;

/// The exports since the last time that none ran, so that the bar only goes forward.
#[derive(Default)]
struct Batch {
    ids: Vec<String>,
    /// What the Dock shows, in percent.
    shown: Option<u32>,
}

impl Global for Batch {}

fn part(ids: &mut Vec<String>, jobs: &[ExportJob]) -> Option<f64> {
    let active: Vec<&ExportJob> = jobs.iter().filter(|job| is_active(job)).collect();
    if active.is_empty() {
        ids.clear();
        return None;
    }
    for job in &active {
        if !ids.contains(&job.id) {
            ids.push(job.id.clone());
        }
    }
    let open = active.iter().map(|job| match job.phase {
        uncut_protocol::ExportPhase::Rendering => 1.0 - part_of(job).unwrap_or(0.0),
        _ => 1.0,
    });
    Some(1.0 - open.sum::<f64>() / ids.len() as f64)
}

/// After any change of the exports of a window.
pub fn follow(cx: &mut App) {
    let shells = routing::shells(cx);
    let jobs = shells.iter().flat_map(|(_, shell)| {
        let exports = shell.read(cx).models.exports.read(cx);
        exports.all().to_vec()
    });
    let jobs: Vec<ExportJob> = jobs.collect();
    let batch = cx.default_global::<Batch>();
    let now = part(&mut batch.ids, &jobs).map(|part| (part * 100.0).round() as u32);
    if batch.shown != now {
        batch.shown = now;
        host_of_app(cx).set_dock_progress(now.map(|now| f64::from(now) / 100.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn job(id: &str, phase: &str, progress: f64) -> ExportJob {
        serde_json::from_value(json!({
            "id": id, "projectDir": "/p", "name": id, "output": "/m/Film.mp4",
            "quality": "standard", "loudness": "normal", "phase": phase, "progress": progress,
            "width": 1920, "height": 1080, "fps": 30, "seconds": 21, "startedAt": "",
        }))
        .unwrap()
    }

    #[test]
    fn a_queue_is_one_bar_that_only_grows() {
        let mut ids = Vec::new();
        let of = |ids: &mut Vec<String>, jobs: &[ExportJob]| part(ids, jobs);
        let waiting = job("b", "queued", 0.0);
        assert_eq!(
            of(&mut ids, &[job("a", "rendering", 0.5), waiting.clone()]),
            Some(0.25)
        );
        assert_eq!(of(&mut ids, &[job("a", "done", 1.0), waiting]), Some(0.5));
        assert_eq!(
            of(&mut ids, &[job("a", "done", 1.0), job("b", "failed", 0.4)]),
            None
        );
        assert!(ids.is_empty());
    }
}
