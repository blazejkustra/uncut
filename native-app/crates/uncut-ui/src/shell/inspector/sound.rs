//! The sections of a sound, and of what its track does to every sound on it.

use gpui::{
    AnyElement, App, IntoElement as _, ParentElement as _, SharedString, Styled as _, div, px,
};
use serde_json::Value as Json;
use uncut_protocol::{AnalysisPhase, AnalyzerName};

use super::rows::{Items, note};
use super::section::Section;
use crate::analyses::is_active as is_running;
use crate::mixer::ducking;
use crate::parts::{Button, Switch, words};
use crate::seen::use_sound;
use crate::theme;
use crate::timeline::board::Lane;
use crate::timeline::plan::{
    self, has_own_sound, is_active, on_track, one, set_item, switch_ducking, switch_track_effect,
};
use crate::values::effects::{DUCK, Effect, SOUND_EFFECTS};
use crate::values::{Keep, Value, apply};

impl Items<'_> {
    pub fn volume(&self, cx: &App) -> Section {
        let mut rows = vec![
            self.value(Value::Volume, cx),
            self.value(Value::FadeIn, cx),
            self.value(Value::FadeOut, cx),
            self.switch(
                "Mute",
                |clip| clip.item.mute == Some(true),
                |board, id, on| {
                    let mute = if on { Json::Bool(true) } else { Json::Null };
                    set_item(
                        board,
                        id,
                        one("mute", mute),
                        if on { "Mute" } else { "Unmute" },
                    )
                },
            ),
        ];
        rows.extend(self.sounds_to_choose(cx));
        rows.extend(self.beats(cx));
        rows.extend(self.detach());
        Section::new("Sound", rows)
    }

    /// The recordings that were lined up with it.
    fn sounds_to_choose(&self, cx: &App) -> Vec<AnyElement> {
        let selected = &self.models.session.read(cx).selected;
        let sounds = self.board.desk().sounds_to_use(selected);
        if sounds.is_empty() {
            return Vec::new();
        }
        let buttons = sounds.into_iter().map(|sound| {
            let (session, seen) = (&self.models.session, &self.models.seen);
            let choose = use_sound(session, seen, selected.clone(), sound.item.clone());
            Button::secondary(SharedString::from(sound.item), sound.name.clone())
                .named(format!("Use the sound of {}", sound.name))
                .height(theme::DENSE)
                .on(sound.is_used)
                .disabled(self.locked.clone())
                .on_press(move |_, window, cx| choose(window, cx))
        });
        let buttons = div()
            .flex()
            .flex_wrap()
            .gap(px(6.0))
            .py(px(4.0))
            .children(buttons);
        vec![note("Use the sound of:"), buttons.into_any_element()]
    }

    /// The timeline snaps to beats once they are found.
    fn beats(&self, cx: &App) -> Option<AnyElement> {
        let media = self.lead.media.as_ref()?;
        let analyses = self.models.analyses.read(cx);
        if analyses.beats().contains_key(&media.id) {
            return None;
        }
        let looked = analyses.jobs_of(&media.id, cx);
        let looked = looked
            .filter(|job| job.analyzer == AnalyzerName::Beats)
            .last();
        if looked.is_some_and(|job| job.phase == AnalysisPhase::Done) {
            return Some(note("No steady beat in this sound."));
        }
        let runs = looked.is_some_and(is_running);
        let (model, id) = (self.models.analyses.clone(), media.id.clone());
        let label = if runs {
            "Finding the beats…"
        } else {
            "Find beats"
        };
        let button = Button::secondary("find-beats", label)
            .disabled(runs.then_some("It is at it already"))
            .on_press(move |_, _, cx| {
                model.update(cx, |it, cx| it.start(&id, &[AnalyzerName::Beats], cx));
            });
        (self.ids.len() == 1).then(|| button.into_any_element())
    }

    /// For one clip that still plays its own sound.
    fn detach(&self) -> Option<AnyElement> {
        let is_one = self.ids.len() == 1;
        let plays = has_own_sound(self.lead) && self.item().mute != Some(true);
        let button = Button::secondary("detach-audio", "Detach audio")
            .disabled(self.locked.clone())
            .on_press({
                let edit = self.edit(plan::detach_audio);
                move |_, window, cx| edit(window, cx)
            });
        (is_one && plays).then(|| button.into_any_element())
    }

    pub fn track_sound(&self, cx: &App) -> Option<Section> {
        let lane = self.board.lane_of(self.lead.id())?;
        let mut rows = vec![note(format!("For everything on {}.", lane.track.name))];
        for effect in SOUND_EFFECTS {
            rows.push(self.sound_effect(lane, effect, cx));
            if is_active(on_track(&lane.track), effect.module) {
                if effect.module == DUCK {
                    rows.extend(self.ducks(lane, cx));
                }
                rows.extend(self.track_numbers(effect, cx));
            }
        }
        Some(Section::new("Track sound", rows))
    }

    fn sound_effect(&self, lane: &Lane, effect: &'static Effect, cx: &App) -> AnyElement {
        let is_on = is_active(on_track(&lane.track), effect.module);
        let (models, id) = (self.models.clone(), lane.track.id.clone());
        let analyses = self.models.analyses.read(cx);
        let speech = ducking::speech_beside(self.board, &lane.track, analyses);
        let switch = Switch::new(effect.name, effect.name, is_on, move |_, window, cx| {
            let planned = |board: &crate::timeline::board::Board, _| {
                let track = plan::track(board, &id)?;
                Ok(match effect.module == DUCK {
                    true => switch_ducking(track, speech.clone(), !is_on),
                    false => switch_track_effect(track, effect, !is_on),
                })
            };
            apply(&models, Keep::Edit, planned, window, cx);
        });
        div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(28.0))
            .child(words(effect.name, theme::SMALL, theme::TEXT).font_weight(theme::MEDIUM))
            .child(switch)
            .into_any_element()
    }

    /// The tracks that push this one down while they sound, and why it doesn't go down yet.
    fn ducks(&self, lane: &Lane, cx: &App) -> Vec<AnyElement> {
        let analyses = self.models.analyses.read(cx);
        let mut rows = ducking::switches(self.models, self.board, &lane.track);
        rows.extend(ducking::obstacle(self.board, &lane.track, analyses).map(note));
        rows
    }

    fn track_numbers(&self, effect: &'static Effect, cx: &App) -> Vec<AnyElement> {
        let params = effect.params.iter();
        let rows = params.map(|param| self.value(Value::TrackEffect(param), cx));
        rows.collect()
    }
}
