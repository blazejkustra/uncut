use uncut_compat::number::{round, to_text};
use uncut_model::timeline::main_starts;
use uncut_model::{Frame, Item, ItemType, Media, MediaKind, Project, Track};

use super::WrittenTimeline;
use super::losses::{Warnings, name_of, warn_of_dissolve, warn_of_losses};

/// The clip before the one that is written.
struct Previous<'a> {
    name: &'a str,
    source_end: Frame,
}

struct EdlWriter<'a> {
    project: &'a Project,
    path: &'a dyn Fn(&Media) -> String,
    lines: Vec<String>,
    warnings: Warnings,
    events: usize,
    previous: Option<Previous<'a>>,
}

pub(super) fn write(project: &Project, path: &dyn Fn(&Media) -> String) -> WrittenTimeline {
    let title = format!("TITLE: {}", on_one_line(&project.name));
    let mut writer = EdlWriter {
        project,
        path,
        lines: vec![title, "FCM: NON-DROP FRAME".to_owned(), String::new()],
        warnings: Warnings::new(),
        events: 0,
        previous: None,
    };
    for track in &project.tracks {
        writer.add_track(track);
    }
    WrittenTimeline {
        text: writer.lines.join("\n") + "\n",
        warnings: writer.warnings.into_iter().collect(),
    }
}

impl<'a> EdlWriter<'a> {
    fn add_track(&mut self, track: &'a Track) {
        if track.is_main() {
            for (item, start) in track.items.iter().zip(main_starts(&track.items)) {
                self.add_item(item, start);
            }
        } else if !track.items.is_empty() {
            let name = &track.name;
            self.warnings.insert(format!(
                "Track {name} isn't in the EDL: an EDL has one picture track."
            ));
        }
    }

    fn add_item(&mut self, item: &Item, start: Frame) {
        warn_of_losses(item, &mut self.warnings);
        let mut all = self.project.media.iter();
        let media = all.find(|media| Some(&media.id) == item.media.as_ref());
        let media = media.filter(|_| item.item_type == ItemType::Clip);
        let Some(media) = media else {
            let name = name_of(item);
            self.warnings
                .insert(format!("{name} isn't in the EDL: it has no source file."));
            self.previous = None;
            return;
        };
        let from = item.in_frame.unwrap_or(0.0);
        let to = from + item.duration;
        let transition = item.transition_in.as_ref();
        if let Some(transition) = transition {
            warn_of_dissolve(item, transition, &mut self.warnings);
        }
        self.events += 1;
        let head = format!("{:03}  AX       {:<5} ", self.events, channels(media));
        let played = self.times([from, to, start, start + item.duration]);
        let dissolve = transition.map_or(0.0, |transition| transition.duration);
        match self.previous.take().filter(|_| dissolve != 0.0) {
            Some(previous) => {
                let cut = self.times([previous.source_end, previous.source_end, start, start]);
                let dissolve = to_text(dissolve);
                self.lines.extend([
                    format!("{head}C        {cut}"),
                    format!("{head}D    {dissolve:0>3} {played}"),
                    format!("* FROM CLIP NAME: {}", on_one_line(previous.name)),
                    format!("* TO CLIP NAME: {}", on_one_line(&media.name)),
                ]);
            }
            None => self.lines.extend([
                format!("{head}C        {played}"),
                format!("* FROM CLIP NAME: {}", on_one_line(&media.name)),
            ]),
        }
        let source = format!("* SOURCE FILE: {}", (self.path)(media));
        self.lines.extend([source, String::new()]);
        self.previous = Some(Previous {
            name: &media.name,
            source_end: to,
        });
    }

    fn times(&self, frames: [Frame; 4]) -> String {
        let fps = self.project.canvas.fps;
        frames.map(|frame| timecode(frame, fps)).join(" ")
    }
}

fn channels(media: &Media) -> &'static str {
    let probe = media.probe.as_ref();
    let is_silent = probe.is_some_and(|probe| probe.has_audio == Some(false));
    if media.kind == MediaKind::Image || is_silent {
        "V"
    } else {
        "AA/V"
    }
}

/// Counts the whole frames of the rate, without dropping any: 29.97 has 30 a second.
fn timecode(frames: Frame, fps: f64) -> String {
    let (frames, base) = (round(frames) as i64, round(fps) as i64);
    let seconds = frames.div_euclid(base);
    format!(
        "{:02}:{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60,
        frames % base
    )
}

fn on_one_line(name: &str) -> String {
    let mut line = String::with_capacity(name.len());
    let mut was_break = false;
    for letter in name.chars() {
        let is_break = matches!(letter, '\r' | '\n');
        if !is_break {
            line.push(letter);
        } else if !was_break {
            line.push(' ');
        }
        was_break = is_break;
    }
    line
}
