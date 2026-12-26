use serde_json::Value;
use uncut_compat::text::trim;
use uncut_model::timeline::{main_end, project_duration};
use uncut_model::{
    CaptionMode, CaptionWord, Frame, Id, Item, ItemType, JsonField, Media, MediaKind, Object, Op,
    TrackKind,
};

use super::DEFAULT_LOOK;
use super::lines::{checked_lines, with_lines};
use super::styles::{CaptionStyle, no_style};
use crate::arrange::{taken_ids, unique_id};
use crate::links::SoundParts;
use crate::plan::fields::{Fields, NewTrack};
use crate::plan::{Desk, Plan, Planned, Spot};
use crate::transcript::{Speech, hesitations_in};

const TRACK_NAME: &str = "Captions";

/// The captions to make from the words of a media.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CaptionsRequest {
    pub media: Id,
    /// line, word or single.
    pub mode: Option<String>,
    /// A text style of the app.
    pub look: Option<String>,
    /// A caption style, for new captions: it wins over the look and the mode.
    pub style: Option<String>,
    /// How words become cards, as in a project.
    pub lines: Option<Value>,
    pub hide_fillers: Option<bool>,
    /// The id of new captions.
    pub id: Option<Id>,
}

/// Captions made or made again.
#[derive(Clone, Debug, PartialEq)]
pub struct MadeCaptions {
    pub plan: Plan,
    pub item: Id,
    pub is_remade: bool,
    pub words: usize,
    /// Corrections and card breaks that were lost, because the words are others now.
    pub fixes_dropped: usize,
}

/// What captions are made of.
struct Material<'a> {
    media: &'a Media,
    words: Vec<CaptionWord>,
    duration: Frame,
    /// Its media isn't heard through the main track.
    any_track: bool,
    lines: Object,
}

impl CaptionsRequest {
    pub fn new(media: Id) -> Self {
        Self {
            media,
            ..Self::default()
        }
    }

    fn look(&self) -> &str {
        self.look.as_deref().unwrap_or(DEFAULT_LOOK)
    }
}

impl Desk {
    /// Makes captions for a media over all it's heard in, on a track of their own. When it has some
    /// they are made again in place, and keep their fixes when the words are the same.
    pub fn make_captions(
        &self,
        speech: &Speech,
        request: &CaptionsRequest,
    ) -> Planned<MadeCaptions> {
        let material = self.caption_material(speech, request)?;
        let is_captions = |spot: &Spot| {
            spot.item.item_type == ItemType::Captions
                && spot.item.source.as_ref() == Some(&material.media.id)
        };
        match self.spots().find(is_captions) {
            Some(own) => self.remake_captions(&own, material, request),
            None => self.new_captions(material, request),
        }
    }

    fn caption_material(
        &self,
        speech: &Speech,
        request: &CaptionsRequest,
    ) -> Planned<Material<'_>> {
        let project = self.project();
        let media = project.media.iter().find(|media| media.id == request.media);
        let media = media.ok_or_else(|| format!("There's no media \"{}\".", request.media))?;
        let name = &media.name;
        if !has_sound(media) {
            return Err(format!(
                "{name} has no sound, so there's nothing to caption."
            ));
        }
        let any_track = !self.is_heard_on_main(media);
        if any_track && !self.is_played(media) {
            return Err(format!(
                "{name} isn't on the timeline: captions follow the items that play it."
            ));
        }
        let look = request.look();
        if self.look_item(look, 1.0).is_none() {
            return Err(format!(
                "There's no text look called {look}. modules_list with kind \"text-style\" lists \
                 them."
            ));
        }
        if let Some(mode) = &request.mode {
            super::check_mode(mode)?;
        }
        if speech.transcript.words.is_empty() {
            return Err(format!("{name}'s transcript has no words."));
        }
        let duration = if any_track {
            project_duration(&project.tracks)
        } else {
            main_end(project)
        };
        let lines = request.lines.as_ref();
        Ok(Material {
            media,
            words: caption_words(speech),
            duration: duration.max(1.0),
            any_track,
            lines: lines.map_or(Ok(Object::new()), |lines| checked_lines(lines, false))?,
        })
    }

    /// Whether a main clip or the microphone under it plays the media.
    fn is_heard_on_main(&self, media: &Media) -> bool {
        let parts = SoundParts::new(&self.project().tracks);
        let is_heard_in = |clip: &Item| {
            let plays = |item: &Item| item.media.as_ref() == Some(&media.id);
            let mut parts = parts.of(clip).into_iter();
            plays(clip) || parts.any(|part| plays(part) && part.mute != Some(true))
        };
        let mut clips = self.spots().filter(Spot::is_main);
        clips.any(|spot| spot.item.item_type == ItemType::Clip && is_heard_in(spot.item))
    }

    fn is_played(&self, media: &Media) -> bool {
        self.spots().any(|spot| {
            matches!(spot.item.item_type, ItemType::Clip | ItemType::Audio)
                && spot.item.media.as_ref() == Some(&media.id)
        })
    }

    fn remake_captions(
        &self,
        own: &Spot,
        material: Material,
        request: &CaptionsRequest,
    ) -> Planned<MadeCaptions> {
        let item = own.item;
        if own.track.locked == Some(true) || item.locked == Some(true) {
            return Err(format!(
                "{}'s captions are locked: unlock them to remake them.",
                material.media.name
            ));
        }
        let old_words = item.words.as_deref().unwrap_or_default();
        let has_same_words = old_words.len() == material.words.len()
            && old_words
                .iter()
                .zip(&material.words)
                .all(|(old, new)| old.text == new.text);
        let had_any_track = item.any_track == Some(true);
        let mut set = Fields::new()
            .value("words", to_list(&material.words))
            .number("start", 0.0)
            .number("duration", material.duration)
            .flag("coversMain", true)
            .when(material.any_track, |set| set.flag("anyTrack", true))
            .when(!material.any_track && had_any_track, |set| {
                set.null("anyTrack")
            });
        if let Some(mode) = &request.mode {
            set = set.text("mode", mode);
        }
        let own_look = item.style.as_ref().and_then(|style| style.get("preset"));
        let own_look = own_look.and_then(Value::as_str);
        if let Some(look) = &request.look
            && Some(look.as_str()) != own_look
            && let Some(fields) = self.look_item(look, material.duration)
        {
            set = set
                .value("style", Value::Object(fields.style))
                .value("transform", Value::Object(fields.transform));
        }
        if request.lines.is_some() {
            let lines = with_lines(own_lines(item), material.lines);
            set = set.value("lines", Value::Object(lines));
        }
        set = match request.hide_fillers {
            Some(true) => set.flag("hideFillers", true),
            Some(false) => set.null("hideFillers"),
            None => set,
        };
        let mut fixes_dropped = 0;
        if !has_same_words {
            fixes_dropped = item.edits.as_ref().map_or(0, Vec::len);
            fixes_dropped += item.breaks.as_ref().map_or(0, Vec::len);
            set = set
                .when(item.edits.is_some(), |set| set.null("edits"))
                .when(item.breaks.is_some(), |set| set.null("breaks"));
        }
        let summary = match fixes_dropped {
            0 => "Remake captions".to_owned(),
            1 => "Remake captions (1 fix dropped)".to_owned(),
            count => format!("Remake captions ({count} fixes dropped)"),
        };
        Ok(MadeCaptions {
            plan: Plan::new(vec![set.update(&item.id)], summary),
            item: item.id.clone(),
            is_remade: true,
            words: material.words.len(),
            fixes_dropped,
        })
    }

    fn new_captions(&self, material: Material, request: &CaptionsRequest) -> Planned<MadeCaptions> {
        let mut taken = taken_ids(self.project());
        if let Some(id) = &request.id {
            if self.is_used(id) {
                return Err(format!("The id \"{id}\" is already used in this project."));
            }
            taken.insert(id.clone());
        }
        let track = unique_id("captions-track", &mut taken);
        let id = request.id.clone();
        let id = id.unwrap_or_else(|| unique_id("captions", &mut taken));
        let style = request.style.as_deref().filter(|style| !style.is_empty());
        let style = style
            .map(|style| CaptionStyle::find(style).ok_or_else(|| no_style(style)))
            .transpose()?;
        let words = material.words.len();
        let item = self.captions_item(&id, material, style, request);
        Ok(MadeCaptions {
            plan: Plan::new(self.insert_captions(track, item), "Make captions"),
            item: id,
            is_remade: false,
            words,
            fixes_dropped: 0,
        })
    }

    fn is_used(&self, id: &str) -> bool {
        let project = self.project();
        self.find(id).is_some()
            || self.track(id).is_some()
            || project.media.iter().any(|media| media.id == id)
    }

    fn captions_item(
        &self,
        id: &str,
        material: Material,
        style: Option<&CaptionStyle>,
        request: &CaptionsRequest,
    ) -> Fields {
        let look = if style.is_some() {
            DEFAULT_LOOK
        } else {
            request.look()
        };
        let look = self.look_item(look, material.duration);
        let look = look.expect("the look was found before");
        let own_mode = style.and_then(|style| style.mode);
        let own_mode = own_mode.map(|mode| mode.to_string());
        let mode = own_mode.or_else(|| request.mode.clone());
        let mode = mode.unwrap_or_else(|| CaptionMode::Line.to_string());
        let height = self.project().canvas.height;
        let lines = Fields::new().number("maxLines", 1.0).into_object();
        Fields::new()
            .text("id", id)
            .text("type", "captions")
            .text("source", &material.media.id)
            .number("start", 0.0)
            .number("duration", material.duration)
            .flag("coversMain", true)
            .when(material.any_track, |item| item.flag("anyTrack", true))
            .text("mode", &mode)
            .value("transform", Value::Object(look.transform))
            .value(
                "style",
                Value::Object(style.map_or(look.style, |style| style.fields(height))),
            )
            .value("lines", Value::Object(with_lines(lines, material.lines)))
            .when(request.hide_fillers == Some(true), |item| {
                item.flag("hideFillers", true)
            })
            .value("words", to_list(&material.words))
    }

    /// Onto a captions track that was left empty, or a new one over everything.
    fn insert_captions(&self, track: Id, item: Fields) -> Vec<Op> {
        let tracks = self.project().tracks.iter();
        let captions_tracks = tracks
            .filter(|track| track.kind == TrackKind::Text && track.name.starts_with(TRACK_NAME));
        let empty = captions_tracks.clone().find(|track| {
            track.items.is_empty() && track.locked != Some(true) && track.hidden != Some(true)
        });
        if let Some(empty) = empty {
            return vec![item.insert_on(&empty.id)];
        }
        let name = match captions_tracks.count() {
            0 => TRACK_NAME.to_owned(),
            count => format!("{TRACK_NAME} {}", count + 1),
        };
        let track = NewTrack {
            id: track,
            kind: TrackKind::Text,
            name,
        };
        vec![track.at(0), item.insert_on(&track.id)]
    }
}

fn has_sound(media: &Media) -> bool {
    let probe = media.probe.as_ref();
    let has_audio = probe.is_some_and(|probe| probe.has_audio == Some(true));
    media.kind == MediaKind::Audio || (media.kind != MediaKind::Image && has_audio)
}

/// The words where they are heard.
fn caption_words(speech: &Speech) -> Vec<CaptionWord> {
    let transcript = &speech.transcript;
    let fillers = hesitations_in(&transcript.words, transcript.language.as_deref());
    let heard = speech.heard().words.into_iter().enumerate();
    heard
        .map(|(index, word)| CaptionWord {
            filler: fillers.contains(&index).then_some(true),
            ..CaptionWord::new(trim(&word.text).to_owned(), word.start, word.end)
        })
        .collect()
}

pub(super) fn to_list<T: JsonField>(values: &[T]) -> Value {
    values.iter().map(JsonField::to_value).collect()
}

pub(super) fn own_lines(item: &Item) -> Object {
    let lines = item.lines.as_ref().map(JsonField::to_value);
    match lines {
        Some(Value::Object(lines)) => lines,
        _ => Object::new(),
    }
}
