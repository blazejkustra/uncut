use std::collections::HashMap;

use uncut_compat::number::{round, to_text};
use uncut_model::timeline::main_starts;
use uncut_model::{Frame, Item, ItemType, Media, Project, Track, TrackKind};

use super::losses::{HELD_FRAME, LONE_SOUND, Losses, NO_FILE, ONE_SPEED, PICTURE_TRACK};
use super::part::Part;
use super::{SourceFile, WrittenTimeline, has_sound};
use crate::links::Links;
use crate::sound::tracks_on;

/// The clip before the one that is written.
struct Previous<'a> {
    name: &'a str,
    source_end: Frame,
}

/// The stretch of its file that an event plays at one even speed, backwards below 0.
struct Source {
    from: Frame,
    to: Frame,
    speed: f64,
}

impl Source {
    fn new(part: &Part) -> Self {
        let (first, last) = (part.media_frame(0.0), part.media_frame(part.moving));
        Self {
            from: first.min(last),
            to: first.max(last),
            speed: (last - first) / part.moving,
        }
    }

    fn entry(&self) -> Frame {
        if self.speed < 0.0 {
            self.to - 1.0
        } else {
            self.from
        }
    }
}

struct EdlWriter<'a> {
    project: &'a Project,
    file: &'a dyn Fn(&Media) -> SourceFile,
    links: Links<'a>,
    /// By item.
    main_starts: HashMap<&'a str, Frame>,
    /// The ids of the tracks that aren't heard.
    silent: Vec<&'a str>,
    lines: Vec<String>,
    losses: Losses,
    events: usize,
    previous: Option<Previous<'a>>,
}

pub(super) fn write(project: &Project, file: &dyn Fn(&Media) -> SourceFile) -> WrittenTimeline {
    let title = format!("TITLE: {}", on_one_line(&project.name));
    let mut writer = EdlWriter {
        project,
        file,
        links: Links::new(&project.tracks),
        main_starts: starts_on_main(project),
        silent: silent_tracks(project),
        lines: vec![title, "FCM: NON-DROP FRAME".to_owned(), String::new()],
        losses: Losses::default(),
        events: 0,
        previous: None,
    };
    for track in &project.tracks {
        writer.add_track(track);
    }
    WrittenTimeline {
        text: writer.lines.join("\n") + "\n",
        warnings: writer.losses.sentences(),
    }
}

impl<'a> EdlWriter<'a> {
    fn add_track(&mut self, track: &'a Track) {
        if track.is_main() {
            for (item, start) in track.items.iter().zip(main_starts(&track.items)) {
                self.add_item(track, item, start);
            }
        } else if track.kind == TrackKind::Audio {
            for item in &track.items {
                if !self.is_cut_with_main(item) {
                    self.losses.of_item(LONE_SOUND, self.project, item);
                }
            }
        } else if !track.items.is_empty() {
            self.losses.of_track(PICTURE_TRACK, track);
        }
    }

    /// Whether an event of a clip on the main track stands for this sound too.
    fn is_cut_with_main(&self, sound: &Item) -> bool {
        let start = sound.start.unwrap_or_default();
        self.links.mates(&sound.id).any(|mate| {
            let clip = mate.item;
            mate.track.is_main()
                && clip.media == sound.media
                && clip.in_frame == sound.in_frame
                && clip.duration == sound.duration
                && self.main_starts.get(clip.id.as_str()) == Some(&start)
        })
    }

    fn add_item(&mut self, track: &Track, item: &'a Item, start: Frame) {
        self.losses.of_any_file(self.project, item);
        let mut all = self.project.media.iter();
        let media = all.find(|media| Some(&media.id) == item.media.as_ref());
        let media = media.filter(|_| item.item_type == ItemType::Clip);
        let Some(media) = media else {
            self.losses.of_item(NO_FILE, self.project, item);
            self.previous = None;
            return;
        };
        let part = Part::new(self.project, item, media, &mut self.losses);
        if part.moving < 1.0 {
            self.previous = None;
            return;
        }
        let source = Source::new(&part);
        if item.speed_curve().is_some() {
            self.losses.of_item(ONE_SPEED, self.project, item);
        }
        if part.moving < part.duration {
            self.losses.of_item(HELD_FRAME, self.project, item);
        }
        let transition = item.transition_in.as_ref();
        if let Some(transition) = transition {
            self.losses.of_transition(self.project, item, transition);
        }
        self.events += 1;
        let head = format!(
            "{:03}  AX       {:<5} ",
            self.events,
            self.channels(track, item, media)
        );
        let played = self.times([source.from, source.to, start, start + part.moving]);
        let dissolve = transition.map_or(0.0, |transition| transition.duration);
        let motion = self.motion(&source);
        match self.previous.take().filter(|_| dissolve != 0.0) {
            Some(previous) => {
                let cut = self.times([previous.source_end, previous.source_end, start, start]);
                let dissolve = to_text(dissolve);
                self.lines.extend([
                    format!("{head}C        {cut}"),
                    format!("{head}D    {dissolve:0>3} {played}{motion}"),
                    format!("* FROM CLIP NAME: {}", on_one_line(previous.name)),
                    format!("* TO CLIP NAME: {}", on_one_line(&media.name)),
                ]);
            }
            None => self.lines.extend([
                format!("{head}C        {played}{motion}"),
                format!("* FROM CLIP NAME: {}", on_one_line(&media.name)),
            ]),
        }
        let path = format!("* SOURCE FILE: {}", (self.file)(media).path);
        self.lines.extend([path, String::new()]);
        self.previous = Some(Previous {
            name: &media.name,
            source_end: source.to,
        });
    }

    /// The line that says how fast the file plays, where it isn't as recorded.
    fn motion(&self, source: &Source) -> String {
        if (source.speed - 1.0).abs() < 1e-3 {
            return String::new();
        }
        let fps = self.project.canvas.fps;
        let sign = if source.speed < 0.0 { "-" } else { "" };
        let rate = source.speed.abs() * round(fps);
        let entry = timecode(source.entry(), fps);
        format!("\nM2   AX       {sign}{rate:05.1}                {entry}")
    }

    fn channels(&self, track: &Track, item: &Item, media: &Media) -> &'static str {
        let is_heard = |track: &Track, item: &Item| {
            item.mute != Some(true) && !self.silent.contains(&track.id.as_str())
        };
        let mut mates = self.links.mates(&item.id);
        let is_audible = is_heard(track, item)
            || mates.any(|mate| mate.item.media == item.media && is_heard(mate.track, mate.item));
        if is_audible && has_sound(media) {
            "AA/V"
        } else {
            "V"
        }
    }

    fn times(&self, frames: [Frame; 4]) -> String {
        let fps = self.project.canvas.fps;
        frames.map(|frame| timecode(frame, fps)).join(" ")
    }
}

fn starts_on_main(project: &Project) -> HashMap<&str, Frame> {
    let items = project.tracks.iter().filter(|track| track.is_main());
    let placed = items.flat_map(|track| track.items.iter().zip(main_starts(&track.items)));
    placed
        .map(|(item, start)| (item.id.as_str(), start))
        .collect()
}

fn silent_tracks(project: &Project) -> Vec<&str> {
    let tracks = project.tracks.iter().zip(tracks_on(project));
    let silent = tracks.filter(|(_, is_on)| !is_on);
    silent.map(|(track, _)| track.id.as_str()).collect()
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
