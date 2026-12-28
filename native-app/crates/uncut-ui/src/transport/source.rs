//! A media of the library in the viewer, with a playhead and marks of its own. The timeline waits
//! underneath where it was.

use std::sync::Arc;

use gpui::Context;
use uncut_core::plan::MediaPart;
use uncut_model::{Media, MediaKind};

use super::{Said, Transport};
use crate::keymap::Command;

const SOUND_SIZE: (f64, f64) = (1920.0, 1080.0);

/// In and Out.
pub(super) type Marks = (Option<f64>, Option<f64>);

pub struct Source {
    pub media: Arc<Media>,
    /// In frames of the project, as all times here.
    pub end: f64,
    pub mark_in: Option<f64>,
    pub mark_out: Option<f64>,
    /// Where the timeline's playhead stays.
    pub(super) home: f64,
}

impl Source {
    fn new(media: Arc<Media>, (mark_in, mark_out): Marks, home: f64) -> Self {
        let probe = media.probe.as_ref();
        Self {
            end: probe.and_then(|probe| probe.frames).unwrap_or(0.0),
            media,
            mark_in,
            mark_out,
            home,
        }
    }

    pub fn is_still(&self) -> bool {
        self.media.kind == MediaKind::Image
    }

    /// Of its picture. A sound is drawn on one of the usual shape.
    pub fn size(&self) -> (f64, f64) {
        let probe = self.media.probe.as_ref();
        let sides = probe.and_then(|probe| Some((probe.width?, probe.height?)));
        sides
            .filter(|_| self.media.kind != MediaKind::Audio)
            .unwrap_or(SOUND_SIZE)
    }

    /// From In to Out. A mark that isn't set is the start or the end.
    pub fn span(&self) -> (f64, f64) {
        let (from, to) = (self.mark_in, self.mark_out);
        (from.unwrap_or(0.0), to.unwrap_or(self.end))
    }

    /// The marked part, None for all of it.
    pub fn part(&self) -> Option<MediaPart> {
        let (from, to) = self.span();
        let has_marks = self.mark_in.or(self.mark_out).is_some();
        (has_marks && to > from).then_some(MediaPart {
            from,
            frames: to - from,
        })
    }

    /// Never empties the other mark without a word.
    fn mark(&mut self, command: Command, frame: f64) -> Option<Said> {
        let (from, to) = self.span();
        if command == Command::MarkOut {
            if frame <= from {
                return Some(Said("Out has to come after In"));
            }
            self.mark_out = Some(frame);
            return None;
        }
        if frame == to || frame >= self.end {
            return Some(Said("In has to come before Out"));
        }
        self.mark_in = Some(frame);
        let passed = self.mark_out.take_if(|to| *to < frame);
        passed.map(|_| Said("Out was before the new In, so it's cleared"))
    }

    /// A handle stops one frame before the other.
    fn drag_mark(&mut self, command: Command, frame: f64) {
        let (from, to) = self.span();
        match command {
            Command::MarkOut => self.mark_out = Some(frame.max(from + 1.0).min(self.end)),
            _ => self.mark_in = Some(frame.min(to - 1.0).max(0.0)),
        }
    }

    /// The next of its start, its marks and its end.
    fn stop_beside(&self, frame: f64, forwards: bool) -> f64 {
        let (from, to) = self.span();
        let stops = [0.0, from, to, self.end];
        match forwards {
            true => stops.into_iter().find(|stop| *stop > frame),
            false => stops.into_iter().rev().find(|stop| *stop < frame),
        }
        .unwrap_or(frame)
    }
}

impl Transport {
    pub fn source(&self) -> Option<&Source> {
        self.source.as_ref()
    }

    /// Where the media in the viewer is.
    pub fn source_frame(&self) -> f64 {
        self.position.frame.floor()
    }

    pub fn point_at(&mut self, media: &Arc<Media>, is_over: bool) {
        let was_over = self.pointed.as_ref().is_some_and(|it| it.id == media.id);
        if is_over || was_over {
            self.pointed = is_over.then(|| media.clone());
        }
    }

    fn shows_source(&self, media: &Media) -> bool {
        let shown = self.source.as_ref();
        shown.is_some_and(|source| source.media.id == media.id)
    }

    pub fn open_source(&mut self, media: &Arc<Media>, plays: bool, cx: &mut Context<Self>) {
        if !self.shows_source(media) {
            let home = self.frame();
            self.leave_skimming();
            self.player.set_playhead(None);
            self.player.set_loudness_gain(0.0);
            self.player.show_source(media, self.fps());
            let marks = self.marks.get(&media.id).copied().unwrap_or_default();
            self.source = Some(Source::new(media.clone(), marks, home));
        }
        if plays {
            self.player.play(1.0);
        }
        self.read(cx);
        cx.notify();
    }

    /// Shows the timeline again. False when nothing lay over it.
    pub fn close_source(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(source) = self.source.take() else {
            return false;
        };
        self.player.show(self.timeline.clone());
        self.player.seek(source.home.min(self.end));
        self.player.set_loudness_gain(self.gain_db);
        self.send_place();
        self.read(cx);
        cx.notify();
        true
    }

    /// Its media may have left the project.
    pub(super) fn forget_lost_source(&mut self) {
        let Some(source) = &self.source else { return };
        let project = self.timeline.as_ref().map(|timeline| timeline.project());
        let media = project.and_then(|project| {
            let mut media = project.media.iter();
            media.find(|media| media.id == source.media.id)
        });
        if media.is_none() {
            self.source = None;
            self.player.set_loudness_gain(self.gain_db);
            self.send_place();
        }
    }

    pub fn seek_source(&mut self, frame: f64, is_drag: bool, cx: &mut Context<Self>) {
        let Some(source) = &self.source else { return };
        let frame = frame.round().clamp(0.0, source.end);
        match is_drag {
            true => self.player.scrub(frame),
            false => self.player.seek(frame),
        }
        self.read(cx);
    }

    fn mark_source(&mut self, command: Command, frame: f64, cx: &mut Context<Self>) {
        let Some(source) = &mut self.source else {
            return;
        };
        if let Some(said) = source.mark(command, frame) {
            cx.emit(said);
        }
        self.keep_marks();
        cx.notify();
    }

    /// The picture goes along with the handle.
    pub fn drag_source_mark(&mut self, command: Command, frame: f64, cx: &mut Context<Self>) {
        let Some(source) = &mut self.source else {
            return;
        };
        source.drag_mark(command, frame.round());
        let (from, to) = source.span();
        self.keep_marks();
        let at = if command == Command::MarkOut {
            to
        } else {
            from
        };
        cx.notify();
        self.seek_source(at, true, cx);
    }

    pub fn clear_source_marks(&mut self, cx: &mut Context<Self>) {
        if let Some(source) = &mut self.source {
            (source.mark_in, source.mark_out) = (None, None);
            self.keep_marks();
            cx.notify();
        }
    }

    fn keep_marks(&mut self) {
        if let Some(source) = &self.source {
            let marks = (source.mark_in, source.mark_out);
            self.marks.insert(source.media.id.clone(), marks);
        }
    }

    /// Another project is open now.
    pub fn forget_marks(&mut self) {
        self.marks.clear();
    }

    /// Plays or pauses the media in the viewer.
    pub fn toggle_source(&mut self) {
        if self.source.as_ref().is_some_and(|it| !it.is_still()) {
            self.play_or_pause();
        }
    }

    /// What a key does to the media in the viewer, or to the one under the pointer. False when it is
    /// for the timeline.
    pub fn take_key(&mut self, command: Command, cx: &mut Context<Self>) -> bool {
        let pointed = self.pointed.clone().filter(|_| command == Command::Play);
        if let Some(media) = pointed.filter(|media| !self.shows_source(media)) {
            self.open_source(&media, media.kind != MediaKind::Image, cx);
            return true;
        }
        let Some(source) = &self.source else {
            return false;
        };
        let (now, end, second) = (self.source_frame(), source.end, self.fps().round());
        let stop = |forwards| source.stop_beside(now, forwards);
        let to = match command {
            Command::Play => return self.then(Self::toggle_source),
            Command::Pause => return self.then(|this| this.player.pause()),
            Command::ShuttleBack => return self.then(|this| this.shuttle(-1.0)),
            Command::ShuttleForward => return self.then(|this| this.shuttle(1.0)),
            Command::MarkIn | Command::MarkOut => {
                self.mark_source(command, now, cx);
                return true;
            }
            Command::Deselect => return self.close_source(cx),
            Command::FrameBack => now - 1.0,
            Command::FrameForward => now + 1.0,
            Command::SecondBack => now - second,
            Command::SecondForward => now + second,
            Command::ToStart => 0.0,
            Command::ToEnd => end,
            Command::PreviousEdit => stop(false),
            Command::NextEdit => stop(true),
            _ => return false,
        };
        self.seek_source(to, false, cx);
        true
    }

    fn then(&mut self, does: impl FnOnce(&mut Self)) -> bool {
        does(self);
        true
    }
}
