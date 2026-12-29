//! How large an export would become, from a few short pieces of it that are made and thrown away.

use std::sync::Arc;

use uncut_media::tools::Tools;
use uncut_media::{Cancel, Encoders};
use uncut_protocol::{Answer, Export, ExportCodec, ExportLoudness, MeasuredExport, Refusal};
use uuid::Uuid;

use super::checks::{Accepted, Checks, no_project};
use super::order::{Told, codec_of};
use super::{Exports, child};
use crate::refusals::of_export as refusal;
use crate::service::{Core, ShownProject};

/// Only the newest question is worked on, and none while an export runs or waits.
pub(crate) fn measure_size(core: &Arc<Core>, asked: Export) -> Answer<MeasuredExport> {
    let exports = Arc::clone(&core.exports);
    let number = exports.sizes.ask();
    core.with_project(no_project, move |open| {
        let cancel = exports.sizes.begin(number);
        let cancel = cancel.filter(|_| exports.open().is_empty());
        cancel.map_or_else(
            || Ok(cancelled()),
            |cancel| measure(&exports, &open, asked, &cancel),
        )
    })
}

pub(crate) fn stop_measuring(core: &Arc<Core>) {
    core.exports.sizes.cancel();
}

fn measure(
    exports: &Exports,
    open: &ShownProject,
    asked: Export,
    cancel: &Cancel,
) -> Result<MeasuredExport, Refusal> {
    let (encoders, tools): (&[Arc<dyn Encoders>], &Tools) = (&exports.encoders, &exports.tools);
    let checks = Checks {
        encoders,
        tools,
        in_use: Vec::new(),
    };
    let Accepted { mut order, .. } = checks.accept(open, &unsaved(asked))?;
    order.is_measured = true;
    let (path, patience) = (tools.path(), child::Patience::default());
    match child::run(&exports.program, &path, &order, cancel, patience, |_| {}) {
        Told::Measured { bytes } => Ok(MeasuredExport {
            bytes: Some(bytes as f64),
            cancelled: None,
        }),
        Told::Failed { message, .. } => Err(refusal("not-measured", message)),
        _ => Ok(cancelled()),
    }
}

/// The same video without what goes beside it, among the temporary files.
fn unsaved(asked: Export) -> Export {
    let codec = asked.video.as_ref().and_then(|video| video.codec);
    let ending = codec_of(codec.unwrap_or(ExportCodec::H264)).extension();
    let name = format!("uncut-size-{}.{ending}", Uuid::new_v4().simple());
    Export {
        output: std::env::temp_dir().join(name).display().to_string(),
        loudness: ExportLoudness::Off,
        subtitles: None,
        review: None,
        ..asked
    }
}

fn cancelled() -> MeasuredExport {
    MeasuredExport {
        bytes: None,
        cancelled: Some(true),
    }
}
