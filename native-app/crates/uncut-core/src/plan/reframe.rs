//! A clip on a canvas of another shape: its box moves so that whoever is in the picture stays in it.

use uncut_compat::number::round;
use uncut_model::{Fit, Item, JsonField, KeyEase, Keyframe, Transform};

use super::box_keys::{says_something, set_keys};
use super::desk::Desk;
use super::fields::Fields;
use super::{Plan, Planned, item_name};
use crate::clip_box::{Rect, Size};
use crate::keys::KeyProperty;
use crate::vision::{check_can_be_seen, seconds_seen};

/// The time constant of the smoothing, in seconds.
const SMOOTH: f64 = 0.4;
const FOLLOWING: Zone = Zone {
    drift: 0.15,
    begins: 0.15,
};
/// The seconds of a small move, and of one across a whole window.
const SHORTEST_MOVE: f64 = 0.5;
const LONGEST_MOVE: f64 = 1.2;
/// Slower than this share of the window a second, the subject counts as still.
const STILL: f64 = 0.1;
const MOST_ZOOM: f64 = 4.0;

/// How the picture pans behind the canvas.
#[derive(Clone, Debug)]
pub(super) struct Pan {
    /// Along x, else along y.
    pub is_across: bool,
    pub size: Size,
    pub zoom: f64,
    /// The canvas along the pan, in pixels, and as a share of the picture.
    view: f64,
    pub window: f64,
    /// Where the window's middle may be, as shares of the picture.
    pub least: f64,
    pub most: f64,
}

/// When the camera moves, by how far the subject is off the middle, as shares of the window.
pub(super) struct Zone {
    /// It rests for as long as the subject stays this near.
    pub drift: f64,
    /// Else it begins to move when the subject passes this.
    pub begins: f64,
}

pub(super) struct Stop {
    pub frame: usize,
    /// The window's middle, as a share of the picture.
    pub middle: f64,
    pub ease: KeyEase,
}

impl Desk {
    /// Why a clip can't be reframed, before anybody looks at its footage.
    pub fn check_reframe(&self, item: &str, zoom: Option<f64>) -> Result<(), String> {
        self.pan_of(item, zoom_of(zoom)).map(drop)
    }

    /// `subject` says where the subject is at a second of the media, 0 to 1 in the picture.
    pub fn reframe(
        &self,
        item: &str,
        zoom: Option<f64>,
        subject: impl Fn(f64) -> Option<Rect>,
    ) -> Planned {
        let pan = self.pan_of(item, zoom_of(zoom))?;
        let spot = self.find(item).ok_or(super::GONE)?;
        let middles: Vec<_> = (0..spot.item.duration as usize)
            .map(|frame| {
                let seconds = seconds_seen(self.project(), spot.item, frame as f64);
                subject(seconds).map(|subject| pan.middle_of(subject))
            })
            .collect();
        let path = path_of(&middles, &pan, self.fps())
            .ok_or("No face or person was found in this clip, so there's nothing to follow.")?;
        let stops = stops_on(&path, &pan, self.fps(), &FOLLOWING);
        let moves = stops
            .windows(2)
            .filter(|pair| pair[0].middle != pair[1].middle);
        let moves = match moves.count() {
            0 => String::new(),
            1 => " (1 move)".to_owned(),
            count => format!(" ({count} moves)"),
        };
        let name = item_name(self.project(), spot.item);
        let transform = self.transform_on(&pan, spot.item, &stops);
        let set = Fields::new().value("transform", transform.to_value());
        let set = set_keys(set, &keys_of(spot.item, &pan, &stops));
        Ok(Plan::new(
            vec![set.update(item)],
            format!("Reframe {name} to follow the subject{moves}"),
        ))
    }

    fn pan_of(&self, item: &str, zoom: f64) -> Result<Pan, String> {
        let spot = self.find(item).ok_or("Pick a clip first.")?;
        if spot.is_locked() {
            return Err("That clip is locked: unlock it to reframe it.".into());
        }
        check_can_be_seen(self.project(), spot.item, "Auto reframe")?;
        let media = self.media_of(spot.item);
        let picture = media.and_then(Size::of_media);
        let picture = picture.ok_or("Uncut doesn't know this video's size yet.")?;
        let canvas = Size::of_canvas(&self.project().canvas);
        Pan::new(canvas, picture, zoom).ok_or_else(|| {
            "This clip already has the canvas's shape: there's nothing to reframe.".into()
        })
    }

    fn transform_on(&self, pan: &Pan, item: &Item, stops: &[Stop]) -> Transform {
        let canvas = &self.project().canvas;
        let along = pan.place(stops.first().map_or(0.5, |stop| stop.middle));
        let (x, y) = if pan.is_across {
            (along, hundredths((canvas.height - pan.size.height) / 2.0))
        } else {
            (hundredths((canvas.width - pan.size.width) / 2.0), along)
        };
        Transform {
            x: Some(x),
            y: Some(y),
            w: Some(hundredths(pan.size.width)),
            h: Some(hundredths(pan.size.height)),
            fit: Some(Fit::Cover),
            scale: (pan.zoom != 1.0).then_some(pan.zoom),
            ..item.transform.clone().unwrap_or(Transform::new())
        }
    }
}

fn zoom_of(asked: Option<f64>) -> f64 {
    asked.unwrap_or(1.0).clamp(1.0, MOST_ZOOM)
}

impl Pan {
    /// None when the picture covers the canvas exactly.
    pub fn new(canvas: Size, picture: Size, zoom: f64) -> Option<Self> {
        let cover = f64::max(canvas.width / picture.width, canvas.height / picture.height);
        let size = Size {
            width: picture.width * cover,
            height: picture.height * cover,
        };
        let is_across = size.width - canvas.width >= size.height - canvas.height;
        let (side, view) = if is_across {
            (size.width, canvas.width)
        } else {
            (size.height, canvas.height)
        };
        if side - view < 1.0 && zoom <= 1.0 {
            return None;
        }
        let reach = (zoom * side - view) / (2.0 * zoom * side);
        Some(Self {
            is_across,
            size,
            zoom,
            view,
            window: view / (zoom * side),
            least: 0.5 - reach,
            most: 0.5 + reach,
        })
    }

    pub fn middle_of(&self, subject: Rect) -> f64 {
        if self.is_across {
            subject.x + subject.w / 2.0
        } else {
            subject.y + subject.h / 2.0
        }
    }

    /// Where the box is when the window's middle is here in the picture.
    fn place(&self, middle: f64) -> f64 {
        self.place_zoomed(middle, self.zoom)
    }

    pub fn place_zoomed(&self, middle: f64, zoom: f64) -> f64 {
        let side = if self.is_across {
            self.size.width
        } else {
            self.size.height
        };
        hundredths(self.view / 2.0 - zoom * (middle - 0.5) * side - side / 2.0)
    }
}

/// Where the window's middle would be to have the subject in it at every frame, without what shakes.
/// None when the subject is never seen.
pub(super) fn path_of(middles: &[Option<f64>], pan: &Pan, fps: f64) -> Option<Vec<f64>> {
    let mut last = middles.iter().find_map(|middle| *middle)?;
    let known: Vec<_> = middles
        .iter()
        .map(|middle| {
            last = middle.unwrap_or(last);
            last
        })
        .collect();
    let mut path = smooth(&known, fps, SMOOTH);
    for middle in &mut path {
        *middle = middle.clamp(pan.least, pan.most);
    }
    Some(path)
}

/// The camera rests until the subject leaves the zone around the middle. One move then takes it to
/// where the subject will be.
pub(super) fn stops_on(path: &[f64], pan: &Pan, fps: f64, zone: &Zone) -> Vec<Stop> {
    let still = STILL * pan.window / fps;
    let mut middle = path[0];
    let mut stops = vec![Stop {
        frame: 0,
        middle,
        ease: KeyEase::Linear,
    }];
    let mut frame = 1;
    let mut rests_from = 0;
    while frame < path.len() {
        let away = path[frame] - middle;
        if away.abs() <= zone.drift * pan.window {
            frame += 1;
            continue;
        }
        let is_off = |at: &usize| (path[*at] - middle) * away.signum() > zone.begins * pan.window;
        frame = (rests_from + 1..frame)
            .rev()
            .take_while(is_off)
            .last()
            .unwrap_or(frame);
        let share = (away.abs() / pan.window).min(1.0);
        let seconds = SHORTEST_MOVE + (LONGEST_MOVE - SHORTEST_MOVE) * share;
        let mut end = (frame + round(seconds * fps).max(1.0) as usize).min(path.len() - 1);
        while end + 1 < path.len() && (path[end + 1] - path[end]) * away.signum() > still {
            end += 1;
        }
        match stops.last_mut() {
            Some(last) if last.frame + 1 >= frame => last.ease = KeyEase::InOut,
            _ => stops.push(Stop {
                frame: frame - 1,
                middle,
                ease: KeyEase::InOut,
            }),
        }
        middle = path[end];
        stops.push(Stop {
            frame: end,
            middle,
            ease: KeyEase::Linear,
        });
        frame = end + 1;
        rests_from = end;
    }
    stops
}

/// A low-pass that runs forwards and then backwards, so that nothing lags.
pub(super) fn smooth(values: &[f64], fps: f64, seconds: f64) -> Vec<f64> {
    let share = 1.0 - (-1.0 / (seconds * fps).max(1e-6)).exp();
    let mut smooth = values.to_vec();
    for at in 1..smooth.len() {
        smooth[at] = smooth[at - 1] + share * (smooth[at] - smooth[at - 1]);
    }
    for at in (0..smooth.len().saturating_sub(1)).rev() {
        smooth[at] = smooth[at + 1] + share * (smooth[at] - smooth[at + 1]);
    }
    smooth
}

pub(super) fn keys_of(item: &Item, pan: &Pan, stops: &[Stop]) -> Vec<Keyframe> {
    let own = [KeyProperty::X, KeyProperty::Y, KeyProperty::Scale];
    let mut keys = keys_without(item.keys.as_deref(), f64::NEG_INFINITY, &own);
    let along = if pan.is_across {
        KeyProperty::X
    } else {
        KeyProperty::Y
    };
    for stop in stops.iter().filter(|_| stops.len() > 1) {
        let mut key = Keyframe::new(stop.frame as f64);
        key.ease = Some(stop.ease);
        along.set(&mut key, pan.place(stop.middle));
        keys.push(key);
    }
    keys.sort_by(|one, other| one.frame.total_cmp(&other.frame));
    keys
}

/// The keys without some of their properties from a frame on, and without those that this empties.
pub(super) fn keys_without(
    keys: Option<&[Keyframe]>,
    from: f64,
    gone: &[KeyProperty],
) -> Vec<Keyframe> {
    let mut keys = keys.unwrap_or_default().to_vec();
    for key in keys.iter_mut().filter(|key| key.frame >= from) {
        gone.iter().for_each(|property| property.clear(key));
    }
    keys.retain(|key| key.frame < from || says_something(key));
    keys
}

pub(super) fn hundredths(value: f64) -> f64 {
    round(value * 100.0) / 100.0
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::json;
    use uncut_model::Project;

    use super::*;
    use crate::clip_box::ClipBox;

    fn desk() -> Desk {
        let project = json!({
            "format": "uncut/0", "name": "Reframe",
            "canvas": { "width": 1080, "height": 1920, "fps": 30 },
            "media": [{ "id": "m", "kind": "video", "name": "Talk", "path": "m.mp4",
                "probe": { "frames": 300, "width": 1920, "height": 1080 } }],
            "tracks": [{ "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [
                { "id": "c", "type": "clip", "media": "m", "duration": 300 },
            ] }],
        });
        Desk::new(Arc::new(Project::from_value(project).unwrap()))
    }

    #[test]
    fn the_person_stays_in_the_picture_and_the_picture_fills_the_canvas() {
        let desk = desk();
        let person = |seconds: f64| 0.3 + 0.35 * ((seconds - 4.0) / 2.0).clamp(0.0, 1.0);
        let subject = |seconds: f64| {
            let x = person(seconds) - 0.05;
            Some(Rect {
                x,
                y: 0.3,
                w: 0.1,
                h: 0.2,
            })
        };
        let plan = desk.reframe("c", None, subject).unwrap();
        assert_eq!(plan.summary, "Reframe Talk to follow the subject (1 move)");
        let after = desk.draft(&plan.ops).unwrap();
        let item = &after.tracks[0].items[0];
        let picture = Size {
            width: 1920.0,
            height: 1080.0,
        };
        for frame in 0..300 {
            let transform = item.transform.as_ref().unwrap();
            let keys = item.keys.as_deref();
            let shown = ClipBox::at(
                transform,
                keys,
                &after.canvas,
                Some(picture),
                f64::from(frame),
            );
            let content = shown.content;
            assert!(
                content.x <= 0.01 && content.x + content.w >= 1079.99,
                "{frame}: {content:?}"
            );
            let at = content.x + person(f64::from(frame) / 30.0) * content.w;
            assert!((150.0..930.0).contains(&at), "{frame}: {at}");
        }
    }

    #[test]
    fn a_clip_without_anybody_is_refused_in_plain_words() {
        let problem = desk().reframe("c", None, |_| None).unwrap_err();
        assert!(problem.starts_with("No face or person"), "{problem}");
    }
}
