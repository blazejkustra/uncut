//! How loud a media is over time, for the line of a ducked sound. The service measures what the
//! mix needs by itself, so here it is only read.

use std::sync::Arc;

use gpui::Context;
use uncut_core::Envelope;
use uncut_model::Id;
use uncut_protocol::AnalyzerName;

use super::{Analyses, Told};

pub(super) enum Level {
    Reading,
    /// Not measured yet, or without a sound.
    Unknown,
    Here(Arc<Envelope>),
}

impl Analyses {
    pub fn level(&self, media: &str) -> Option<Arc<Envelope>> {
        match self.levels.get(media)? {
            Level::Here(envelope) => Some(envelope.clone()),
            Level::Reading | Level::Unknown => None,
        }
    }

    pub fn need_levels(&mut self, media: &[Id], cx: &mut Context<Self>) {
        for id in media {
            if !self.levels.contains_key(id) {
                self.read_level(id, cx);
            }
        }
    }

    /// Reads the levels again that are in use, once a job or an export has measured them.
    pub(super) fn level_changed(&mut self, media: &str, cx: &mut Context<Self>) {
        if self.levels.contains_key(media) {
            self.read_level(media, cx);
        }
    }

    fn read_level(&mut self, media: &str, cx: &mut Context<Self>) {
        if self.level(media).is_none() {
            self.levels.insert(media.to_string(), Level::Reading);
        }
        let found = self.cached(media, AnalyzerName::Loudness, &["silence"]);
        let (id, dir) = (media.to_string(), self.dir(cx));
        cx.spawn(async move |this, cx| {
            let level = level_of(found.await);
            this.update(cx, |this, cx| {
                if this.dir(cx) != dir {
                    return;
                }
                let is_here = matches!(level, Level::Here(_));
                this.levels.insert(id, level);
                if is_here {
                    this.version += 1;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn is_reading_levels(&self) -> bool {
        let mut levels = self.levels.values();
        levels.any(|level| matches!(level, Level::Reading))
    }
}

fn level_of(found: Told) -> Level {
    let result = found.ok().flatten().unwrap_or_default();
    match Envelope::from_stored(&result["envelope"]) {
        Some(envelope) => Level::Here(Arc::new(envelope)),
        None => Level::Unknown,
    }
}
