//! The words of the captions as a file of their own, without the film.

use std::rc::Rc;

use gpui::{App, Context, Window};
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
        let start = format!("{folder}/{}", self.file(cx));
        let ending = ending(format);
        let overwrite = replaces.then_some(true);
        let languages = self.choices.written_languages(&self.film).into_iter();
        let mut asked: Vec<_> = languages
            .map(|language| SaveSubtitles {
                output: match &language.code {
                    Some(code) => format!("{start}.{code}.{ending}"),
                    None => format!("{start}.{ending}"),
                },
                overwrite,
                language: Some(language.key.clone()),
            })
            .collect();
        if asked.is_empty() {
            asked.push(SaveSubtitles {
                output: format!("{start}.{ending}"),
                overwrite,
                language: None,
            });
        }
        self.is_asking = true;
        self.problem = None;
        let exports = self.models.exports.clone();
        exports.update(cx, |exports, cx| exports.remember(&self.folder, cx));
        let client = self.models.session.read(cx).client.clone();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let mut written = Vec::new();
            let mut refused = None;
            for asked in asked {
                match call::<ExportSubtitlesFile>(&client, asked).await {
                    Ok(saved) => written.push(saved.path),
                    Err(refusal) => {
                        refused = Some(refusal);
                        break;
                    }
                }
            }
            this.update_in(cx, |this, window, cx| {
                this.is_asking = false;
                match refused {
                    None => say_written(&written, window, cx),
                    Some(refusal) => {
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

fn say_written(paths: &[String], window: &mut Window, cx: &mut App) {
    let Some(first) = paths.first().cloned() else {
        return;
    };
    let says = match paths.len() {
        1 => format!("{} is written", file_name(&first)),
        count => format!("{count} subtitles files are written"),
    };
    let show = Rc::new(move |window: &mut Window, cx: &mut App| {
        crate::away::reveal(first.as_ref(), window, cx);
    });
    Popups::toast(Toast::new(says).action("Show in Finder", show), window, cx);
}
