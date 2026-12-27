//! The timeline as a file for another editor, and what that file can't carry.

use std::rc::Rc;

use gpui::{App, Context, IntoElement, ParentElement as _, Styled as _, Window, div};
use uncut_core::interchange::TimelineFormat;
use uncut_protocol::{ExportTimelineFile, SaveTimeline, call};

use super::subtitles::Asked;
use super::{ExportSheet, Problem};
use crate::exports::file_name;
use crate::left_out;
use crate::parts::{Button, Popups, Toast};
use crate::theme;

const EMPTY: &str = "There is nothing on the timeline yet";
const FORMATS: [(Option<TimelineFormat>, &str); 3] = [
    (None, "None"),
    (Some(TimelineFormat::Fcpxml), ".fcpxml"),
    (Some(TimelineFormat::Edl), ".edl"),
];

/// A file that was written without all of the timeline.
pub struct Lossy {
    pub name: String,
    pub lost: Vec<String>,
}

impl Lossy {
    pub fn words(&self) -> String {
        left_out::summary(&format!("{} is written.", self.name), &self.lost)
    }

    pub fn see_all(&self) -> Button {
        let (name, lost) = (self.name.clone(), self.lost.clone());
        Button::secondary("see-all", "See all").on_press(move |_, window, cx| {
            left_out::open(&name, &lost, window, cx);
        })
    }
}

impl ExportSheet {
    pub(super) fn other_editor(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let now = self.choices.timeline;
        let chosen = FORMATS.iter().position(|(it, _)| *it == now).unwrap_or(0);
        let names = FORMATS.iter().map(|(_, name)| name.to_string()).collect();
        let is_empty = self.film.end <= 0.0;
        let format = self
            .select(
                "other-editor",
                "For another editor",
                names,
                chosen,
                cx,
                |index, it| it.timeline = FORMATS[index].0,
            )
            .disabled(is_empty.then_some(EMPTY));
        let this = cx.entity();
        let write = (now.is_some() && !is_empty).then(|| {
            Button::quiet("write-timeline", "Write this file")
                .named("Write the timeline file")
                .size(theme::SMALL)
                .height(theme::DENSE)
                .colour(theme::TEXT_2)
                .on_press(move |_, window, cx| {
                    this.update(cx, |this, cx| this.save_timeline(false, window, cx));
                })
        });
        div().flex().items_center().children(write).child(format)
    }

    pub(super) fn save_timeline(
        &mut self,
        replaces: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(format) = self.choices.timeline.filter(|_| !self.is_asking) else {
            return;
        };
        let folder = self.folder.trim_end_matches('/');
        let output = format!("{folder}/{}.{}", self.file(cx), format.ending());
        let asked = SaveTimeline {
            output,
            overwrite: replaces.then_some(true),
        };
        self.is_asking = true;
        self.problem = None;
        self.lossy = None;
        let exports = self.models.exports.clone();
        exports.update(cx, |exports, cx| exports.remember(&self.folder, cx));
        let client = self.models.session.read(cx).client.clone();
        let saved = call::<ExportTimelineFile>(&client, asked);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let saved = saved.await;
            this.update_in(cx, |this, window, cx| {
                this.is_asking = false;
                match saved {
                    Ok(saved) => {
                        let name = file_name(&saved.path).to_string();
                        let toast = Toast::new(format!("{name} is written"));
                        let show = Rc::new(move |window: &mut Window, cx: &mut App| {
                            crate::away::reveal(saved.path.as_ref(), window, cx);
                        });
                        Popups::toast(toast.action("Show in Finder", show), window, cx);
                        let lost = saved.warnings;
                        this.lossy = (!lost.is_empty()).then_some(Lossy { name, lost });
                    }
                    Err(refusal) => {
                        this.problem = Some(Problem {
                            can_replace: refusal.reason == "exists",
                            words: refusal.message.into(),
                            of: Asked::Timeline,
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
