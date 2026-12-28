use serde_json::Value;
use uncut_compat::text::trim;
use uncut_model::{
    CaptionMode, CaptionWord, DeleteItem, DeleteTrack, Id, Item, ItemType, JsonField, Media,
    MediaKind, Object, Op, TrackKind,
};

use super::DEFAULT_LOOK;
use super::cover::{film_end, from_the_start};
use super::lines::{checked_lines, with_lines};
use super::sources::{Section, joined_halves, joined_words, sections_of, with_fixes, words_set};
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
    /// Makes captions for a media over all it's heard in. They join the captions of other media on
    /// its track, else they get a track of their own. When it has some they are made again in
    /// place, and keep their fixes when the words are the same.
    pub fn make_captions(
        &self,
        speech: &Speech,
        request: &CaptionsRequest,
    ) -> Planned<MadeCaptions> {
        self.make_one_lane(&[(&request.media, speech)], request)
    }

    /// Makes one captions item for several media. It replaces all captions they had.
    pub fn make_one_lane(
        &self,
        spoken: &[(&Id, &Speech)],
        request: &CaptionsRequest,
    ) -> Planned<MadeCaptions> {
        let materials = spoken.iter();
        let materials = materials
            .map(|(media, speech)| self.caption_material(media, speech, request))
            .collect::<Planned<Vec<_>>>()?;
        let is_of = |spot: &Spot, material: &Material| {
            let captioned = spot.item.captioned_media();
            captioned.contains(&material.media.id.as_str())
        };
        let own = self.spots();
        let own: Vec<_> = own
            .filter(|spot| materials.iter().any(|material| is_of(spot, material)))
            .collect();
        if let Some((lane, others)) = own.split_first() {
            return self.remake_captions(lane, others, materials, request);
        }
        match self.lane_to_join(&materials, request) {
            Some(lane) => self.join_captions(&lane, materials, request),
            None => self.new_captions(materials, request),
        }
    }

    fn caption_material(
        &self,
        media: &str,
        speech: &Speech,
        request: &CaptionsRequest,
    ) -> Planned<Material<'_>> {
        let known = self.media(media);
        let media = known.ok_or_else(|| format!("There's no media \"{media}\"."))?;
        let name = &media.name;
        if !has_sound(media) {
            return Err(format!(
                "{name} has no sound, so there's nothing to caption."
            ));
        }
        if !self.is_heard_on_main(&media.id) && !self.is_played(&media.id) {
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
        let lines = request.lines.as_ref();
        Ok(Material {
            media,
            words: caption_words(speech),
            lines: lines.map_or(Ok(Object::new()), |lines| checked_lines(lines, false))?,
        })
    }

    fn needs_any_track(&self, sections: &[Section]) -> bool {
        let mut sections = sections.iter();
        sections.any(|section| !self.is_heard_on_main(&section.source))
    }

    /// Captions of other media on the same track that look as asked.
    fn lane_to_join(&self, materials: &[Material], request: &CaptionsRequest) -> Option<Spot<'_>> {
        if request.id.is_some() || request.style.is_some() {
            return None;
        }
        let wanted: Vec<_> = materials
            .iter()
            .map(|material| &*material.media.id)
            .collect();
        let looks_alike = |item: &Item| {
            let own_mode = item.mode.unwrap_or(CaptionMode::Line).to_string();
            let mode = request.mode.as_ref();
            let look = request.look.as_deref();
            mode.is_none_or(|mode| *mode == own_mode)
                && look.is_none_or(|look| own_look(item) == Some(look))
        };
        self.spots().find(|spot| {
            let captioned = spot.item.captioned_media();
            !captioned.is_empty()
                && !spot.is_locked()
                && looks_alike(spot.item)
                && self.share_a_track(&wanted, &captioned)
        })
    }

    /// Whether all of these media are heard on one track together with one of the others.
    fn share_a_track(&self, wanted: &[&str], others: &[&str]) -> bool {
        let is_on_main = |media: &&str| self.is_heard_on_main(media);
        if wanted.iter().all(is_on_main) {
            return others.iter().any(is_on_main);
        }
        self.project().tracks.iter().any(|track| {
            let plays = |media: &&str| {
                let mut items = track.items.iter();
                items.any(|item| plays_media(item, media))
            };
            wanted.iter().all(plays) && others.iter().any(plays)
        })
    }

    /// Whether a main clip or the microphone under it plays the media.
    fn is_heard_on_main(&self, media: &str) -> bool {
        let parts = SoundParts::new(&self.project().tracks);
        let is_heard_in = |clip: &Item| {
            let plays = |item: &Item| item.media.as_deref() == Some(media);
            let mut parts = parts.of(clip).into_iter();
            plays(clip) || parts.any(|part| plays(part) && part.mute != Some(true))
        };
        let mut clips = self.spots().filter(Spot::is_main);
        clips.any(|spot| spot.item.item_type == ItemType::Clip && is_heard_in(spot.item))
    }

    fn is_played(&self, media: &str) -> bool {
        self.spots().any(|spot| plays_media(spot.item, media))
    }

    /// Makes captions again, and takes the others away: their words go into the first.
    fn remake_captions(
        &self,
        lane: &Spot,
        others: &[Spot],
        materials: Vec<Material>,
        request: &CaptionsRequest,
    ) -> Planned<MadeCaptions> {
        let mut own = std::iter::once(lane).chain(others);
        if let Some(locked) = own.find(|spot| spot.is_locked()) {
            let captioned = locked.item.captioned_media();
            let mut made_of = materials.iter().map(|material| material.media);
            let media = made_of.find(|media| captioned.contains(&media.id.as_str()));
            return Err(format!(
                "{}'s captions are locked: unlock them to remake them.",
                media.map_or("The media", |media| &media.name)
            ));
        }
        let old = std::iter::once(lane).chain(others);
        let old = joined_halves(old.flat_map(|spot| sections_of(spot.item)));
        let words = materials.iter().map(|material| material.words.len()).sum();
        let lines = materials[0].lines.clone();
        let (sections, fixes_dropped) = self.remade_sections(old, materials);
        let summary = match fixes_dropped {
            0 => "Remake captions".to_owned(),
            1 => "Remake captions (1 fix dropped)".to_owned(),
            count => format!("Remake captions ({count} fixes dropped)"),
        };
        let beside = others.iter().filter(|other| other.lane == lane.lane);
        let halves: Vec<_> = std::iter::once(lane)
            .chain(beside)
            .map(|spot| &**spot.item)
            .collect();
        let mut ops = vec![self.lane_update(&halves, &sections, lines, request)];
        ops.extend(
            others
                .iter()
                .map(|other| DeleteItem::new(other.item.id.clone()).into()),
        );
        let mut left = others.chunk_by(|one, next| one.lane == next.lane);
        let is_empty = |gone: &&[Spot]| gone[0].track.items.len() == gone.len();
        ops.extend(
            left.by_ref()
                .filter(is_empty)
                .map(|gone| DeleteTrack::new(gone[0].track.id.clone()).into()),
        );
        Ok(MadeCaptions {
            plan: Plan::new(ops, summary),
            item: lane.item.id.clone(),
            is_remade: true,
            words,
            fixes_dropped,
        })
    }

    /// The new words in the place of the old ones, with their fixes where the words are the same,
    /// and how many fixes were lost. Media that isn't heard any more goes.
    fn remade_sections(
        &self,
        old: Vec<Section>,
        materials: Vec<Material>,
    ) -> (Vec<Section>, usize) {
        let mut new: Vec<_> = materials.into_iter().map(Section::from).collect();
        let mut sections: Vec<Section> = Vec::new();
        let mut fixes_dropped = 0;
        for section in old {
            let own = new.iter().position(|fresh| fresh.source == section.source);
            match own.map(|index| new.remove(index)) {
                Some(fresh) if fresh.says_the_same(&section) => sections.push(Section {
                    words: fresh.words,
                    ..section
                }),
                Some(fresh) => {
                    fixes_dropped += section.fixes();
                    sections.push(fresh);
                }
                None if self.is_played(&section.source) => sections.push(section),
                None => {}
            }
        }
        sections.extend(new);
        (sections, fixes_dropped)
    }

    fn join_captions(
        &self,
        lane: &Spot,
        materials: Vec<Material>,
        request: &CaptionsRequest,
    ) -> Planned<MadeCaptions> {
        let words = materials.iter().map(|material| material.words.len()).sum();
        let lines = materials[0].lines.clone();
        let mut sections = sections_of(lane.item);
        sections.extend(materials.into_iter().map(Section::from));
        let update = self.lane_update(&[lane.item], &sections, lines, request);
        Ok(MadeCaptions {
            plan: Plan::new(vec![update], "Make captions"),
            item: lane.item.id.clone(),
            is_remade: false,
            words,
            fixes_dropped: 0,
        })
    }

    fn lane_update(
        &self,
        halves: &[&Item],
        sections: &[Section],
        lines: Object,
        request: &CaptionsRequest,
    ) -> Op {
        let item = halves[0];
        let any_track = self.needs_any_track(sections);
        let duration = film_end(self.project(), any_track);
        let had_any_track = item.any_track == Some(true);
        let mut set = from_the_start(words_set(item, sections), halves)
            .number("duration", duration)
            .flag("coversMain", true)
            .when(any_track, |set| set.flag("anyTrack", true))
            .when(!any_track && had_any_track, |set| set.null("anyTrack"));
        if let Some(mode) = &request.mode {
            set = set.text("mode", mode);
        }
        if let Some(look) = &request.look
            && Some(look.as_str()) != own_look(item)
            && let Some(fields) = self.look_item(look, duration)
        {
            set = set
                .value("style", Value::Object(fields.style))
                .value("transform", Value::Object(fields.transform));
        }
        if request.lines.is_some() {
            let lines = with_lines(own_lines(item), lines);
            set = set.value("lines", Value::Object(lines));
        }
        let set = match request.hide_fillers {
            Some(true) => set.flag("hideFillers", true),
            Some(false) => set.null("hideFillers"),
            None => set,
        };
        with_fixes(set, item, sections).update(&item.id)
    }

    fn new_captions(
        &self,
        materials: Vec<Material>,
        request: &CaptionsRequest,
    ) -> Planned<MadeCaptions> {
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
        let lines = materials[0].lines.clone();
        let sections: Vec<_> = materials.into_iter().map(Section::from).collect();
        let words = sections.iter().map(|section| section.words.len()).sum();
        let item = self.captions_item(&id, &sections, lines, style, request);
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
        sections: &[Section],
        lines: Object,
        style: Option<&CaptionStyle>,
        request: &CaptionsRequest,
    ) -> Fields {
        let any_track = self.needs_any_track(sections);
        let duration = film_end(self.project(), any_track);
        let look = if style.is_some() {
            DEFAULT_LOOK
        } else {
            request.look()
        };
        let look = self.look_item(look, duration);
        let look = look.expect("the look was found before");
        let own_mode = style.and_then(|style| style.mode);
        let own_mode = own_mode.map(|mode| mode.to_string());
        let mode = own_mode.or_else(|| request.mode.clone());
        let mode = mode.unwrap_or_else(|| CaptionMode::Line.to_string());
        let height = self.project().canvas.height;
        let own_lines = Fields::new().number("maxLines", 1.0).into_object();
        Fields::new()
            .text("id", id)
            .text("type", "captions")
            .text("source", &sections[0].source)
            .number("start", 0.0)
            .number("duration", duration)
            .flag("coversMain", true)
            .when(any_track, |item| item.flag("anyTrack", true))
            .text("mode", &mode)
            .value("transform", Value::Object(look.transform))
            .value(
                "style",
                Value::Object(style.map_or(look.style, |style| style.fields(height))),
            )
            .value("lines", Value::Object(with_lines(own_lines, lines)))
            .when(request.hide_fillers == Some(true), |item| {
                item.flag("hideFillers", true)
            })
            .value("words", to_list(&joined_words(sections)))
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

impl From<Material<'_>> for Section {
    fn from(material: Material) -> Self {
        Self::new(material.media.id.clone(), material.words)
    }
}

fn plays_media(item: &Item, media: &str) -> bool {
    matches!(item.item_type, ItemType::Clip | ItemType::Audio)
        && item.media.as_deref() == Some(media)
}

fn own_look(item: &Item) -> Option<&str> {
    item.style.as_ref()?.get("preset")?.as_str()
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
