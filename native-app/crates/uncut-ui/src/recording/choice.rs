//! What is recorded and what becomes of it, as this Mac remembers it.

use std::path::{Path, PathBuf};

use jiff::ZonedDateTime;
use serde::{Deserialize, Serialize};
use uncut_media::capture::{Device, Input, Part, Right, Source};
use uncut_protocol::{MultiLayout, Orientation, TakeKind};

const CAMERA_HEIGHT: u32 = 1080;

/// A camera or a microphone.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Pick {
    #[default]
    Off,
    /// The first there is.
    Usual,
    This(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Choice {
    /// A screen or a window, by its id. Windows are forgotten when Uncut quits.
    pub source: Option<String>,
    pub camera: Pick,
    pub microphone: Pick,
    pub system: bool,
    pub layout: MultiLayout,
    /// The project plays while something is recorded. None for the usual, which is to play it when
    /// only sounds are recorded.
    pub plays: Option<bool>,
    pub mutes: bool,
    pub places: bool,
    /// Where the small recorder was left.
    pub bar: Option<BarPlace>,
    pub phone: OfPhone,
}

/// A simulator, an emulator or a phone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Phone {
    pub id: String,
    pub name: String,
}

/// What is recorded of one, and how.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct OfPhone {
    pub chosen: Option<Phone>,
    /// The longest a take gets.
    pub seconds: f64,
    /// None for the way it is held already.
    pub held: Option<Orientation>,
    /// Opened first, by its id. Empty for what shows already.
    pub app: String,
    pub shows_touches: bool,
    pub cuts_still_parts: bool,
}

impl Default for OfPhone {
    fn default() -> Self {
        Self {
            chosen: None,
            seconds: 120.0,
            held: None,
            app: String::new(),
            shows_touches: true,
            cuts_still_parts: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BarPlace {
    /// The number macOS has for the screen.
    pub screen: u32,
    pub x: f32,
    pub y: f32,
}

impl Default for Choice {
    fn default() -> Self {
        Self {
            source: None,
            camera: Pick::Off,
            microphone: Pick::Usual,
            system: false,
            layout: MultiLayout::default(),
            plays: None,
            mutes: false,
            places: true,
            bar: None,
            phone: OfPhone::default(),
        }
    }
}

impl Pick {
    pub fn is_on(&self) -> bool {
        *self != Self::Off
    }

    /// The one that is there. A device that went away is replaced by the first.
    pub fn of<'a>(&self, devices: &'a [Device]) -> Option<&'a Device> {
        let first = || devices.first();
        match self {
            Self::Off => None,
            Self::Usual => first(),
            Self::This(id) => devices
                .iter()
                .find(|device| device.id == *id)
                .or_else(first),
        }
    }
}

/// The devices and sources as they are now.
#[derive(Clone, Debug, Default)]
pub struct There {
    pub cameras: Vec<Device>,
    pub microphones: Vec<Device>,
    /// Empty while no source is chosen.
    pub sources: Vec<Source>,
}

impl Choice {
    /// Without the camera or the microphone when this Mac has none now.
    pub fn among(&self, there: &There) -> Self {
        let mut choice = self.clone();
        if there.cameras.is_empty() {
            choice.camera = Pick::Off;
        }
        if there.microphones.is_empty() {
            choice.microphone = Pick::Off;
        }
        choice
    }

    pub fn plays(&self) -> bool {
        let is_seen = self.source.is_some() || self.camera.is_on();
        self.plays.unwrap_or(!is_seen)
    }

    pub fn parts(&self) -> Vec<Part> {
        let is_on = |part: &Part| match part {
            Part::Screen => self.source.is_some(),
            Part::Camera => self.camera.is_on(),
            Part::Microphone => self.microphone.is_on(),
            Part::System => self.system,
        };
        Part::ALL.into_iter().filter(is_on).collect()
    }

    /// What macOS has to allow for it, each once.
    pub fn rights(&self) -> Vec<Right> {
        let mut rights: Vec<_> = self.parts().into_iter().map(Part::right).collect();
        rights.dedup();
        rights.sort_by_key(|right| *right as u8);
        rights.dedup();
        rights
    }

    pub fn inputs(&self, there: &There) -> Result<Vec<Input>, &'static str> {
        let mut inputs = Vec::new();
        for part in self.parts() {
            inputs.push(match part {
                Part::Screen => Input::Screen(self.source.clone().unwrap_or_default()),
                Part::Camera => {
                    let camera = self.camera.of(&there.cameras);
                    let camera = camera.ok_or("There is no camera on this Mac")?;
                    Input::Camera(camera.id.clone(), CAMERA_HEIGHT)
                }
                Part::Microphone => {
                    let microphone = self.microphone.of(&there.microphones);
                    let microphone = microphone.ok_or("There is no microphone on this Mac")?;
                    Input::Microphone(microphone.id.clone())
                }
                Part::System => Input::System,
            });
        }
        Ok(inputs)
    }

    /// The name of the device behind a part, for the media's source.
    pub fn device(&self, part: Part, there: &There) -> Option<String> {
        let device = match part {
            Part::Camera => self.camera.of(&there.cameras),
            Part::Microphone => self.microphone.of(&there.microphones),
            Part::Screen | Part::System => None,
        };
        device.map(|device| device.name.clone())
    }
}

/// Several files have a folder of their own.
pub fn folder_name(inputs: &[Input]) -> Option<String> {
    (inputs.len() > 1).then(|| format!("Take {}", stamp()))
}

pub fn files_in(folder: &Path, inputs: Vec<Input>) -> Vec<(Input, PathBuf)> {
    let is_alone = inputs.len() == 1;
    let named = inputs.into_iter().map(|input| {
        let (alone, together) = names_of(input.part());
        let kind = if input.part().is_sound() {
            "m4a"
        } else {
            "mp4"
        };
        let name = match is_alone {
            true => format!("{alone} {}.{kind}", stamp()),
            false => format!("{together}.{kind}"),
        };
        (input, folder.join(name))
    });
    named.collect()
}

fn names_of(part: Part) -> (&'static str, &'static str) {
    match part {
        Part::Screen => ("Screen", "screen"),
        Part::Camera => ("Camera", "camera"),
        Part::Microphone => ("Voiceover", "mic"),
        Part::System => ("Mac sound", "system"),
    }
}

pub fn kind_of(part: Part) -> TakeKind {
    match part {
        Part::Screen => TakeKind::Screen,
        Part::Camera => TakeKind::Camera,
        Part::Microphone => TakeKind::Voiceover,
        Part::System => TakeKind::System,
    }
}

fn stamp() -> String {
    ZonedDateTime::now().strftime("%Y%m%d-%H%M%S").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_that_is_gone_is_left_out_and_not_asked_for_until_it_is_back() {
        let choice = Choice {
            source: Some("screen:1".into()),
            camera: Pick::This("desk".into()),
            ..Choice::default()
        };
        let mut there = There::default();
        let left = choice.among(&there);
        assert_eq!(left.rights(), [Right::Screen]);
        assert_eq!(left.inputs(&there).unwrap().len(), 1);
        there.cameras.push(Device {
            id: "desk".into(),
            name: "Desk camera".into(),
        });
        let back = choice.among(&there);
        assert_eq!(back.rights(), [Right::Screen, Right::Camera]);
        assert_eq!(back.camera, choice.camera);
    }

    #[test]
    fn the_project_plays_for_a_voiceover_and_rests_for_pictures() {
        let voice = Choice::default();
        assert!(voice.plays());
        let screen = Choice {
            source: Some("screen:1".into()),
            system: true,
            ..Choice::default()
        };
        assert!(!screen.plays());
        assert_eq!(screen.rights(), [Right::Screen, Right::Microphone]);
        let chosen = Choice {
            plays: Some(true),
            ..screen
        };
        assert!(chosen.plays());
    }
}
