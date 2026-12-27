//! The words of the captions as a file of their own, without the film.

use gpui::{Context, Window};
use uncut_protocol::{ExportSubtitlesFile, SaveSubtitles, SubtitleFormat, call};

use super::{ExportSheet, Problem};
use crate::exports::file_name;
use crate::parts::{Popups, Toast};

/// What the user asked to have written.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    Film,
    Subtitles,
    Timeline,
}

pub fn ending(format: SubtitleFormat) -> &'static str {
    match format {
        SubtitleFormat::Srt => "srt",
        SubtitleFormat::Vtt => "vtt",
    }
}

impl ExportSheet {
    pub(super) fn save_subtitles(
        &mut self,
        replaces: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(format) = self.choices.subtitles.filter(|_| !self.is_asking) else {
            return;
        };
        let folder = self.folder.trim_end_matches('/');
        let output = format!("{folder}/{}.{}", self.file(cx), ending(format));
        let asked = SaveSubtitles {
            output,
            overwrite: replaces.then_some(true),
        };
        self.is_asking = true;
        self.problem = None;
        let exports = self.models.exports.clone();
        exports.update(cx, |exports, cx| exports.remember(&self.folder, cx));
        let client = self.models.session.read(cx).client.clone();
        let saved = call::<ExportSubtitlesFile>(&client, asked);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let saved = saved.await;
            this.update_in(cx, |this, window, cx| {
                this.is_asking = false;
                match saved {
                    Ok(saved) => {
                        let name = file_name(&saved.path).to_string();
                        let toast = Toast::new(format!("{name} is written"));
                        let show =
                            std::rc::Rc::new(move |window: &mut Window, cx: &mut gpui::App| {
                                crate::away::reveal(saved.path.as_ref(), window, cx);
                            });
                        Popups::toast(toast.action("Show in Finder", show), window, cx);
                    }
                    Err(refusal) => {
                        this.problem = Some(Problem {
                            can_replace: refusal.reason == "exists",
                            words: refusal.message.into(),
                            of: Asked::Subtitles,
                        });
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}
