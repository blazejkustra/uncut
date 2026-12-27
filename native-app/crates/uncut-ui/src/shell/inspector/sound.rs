//! The sections of a sound, and of what its track does to every sound on it.

use gpui::{AnyElement, App, IntoElement as _, ParentElement as _, Styled as _, div, px};
use serde_json::Value as Json;
use uncut_model::Id;
use uncut_protocol::{AnalysisPhase, AnalyzerName};

use super::rows::{Items, note};
use super::section::Section;
use crate::analyses::is_active as is_running;
use crate::parts::{Button, Switch, words};
use crate::theme;
use crate::timeline::board::Lane;
use crate::timeline::plan::{
    self, ducks_under, has_own_sound, is_active, on_track, one, set_ducks_under, set_item,
    switch_track_effect,
};
use crate::values::effects::{DUCK, Effect, SOUND_EFFECTS};
use crate::values::{Keep, Value, apply};
use uncut_model::TrackKind;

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
        rows.extend(self.beats(cx));
        rows.extend(self.detach());
        Section::new("Sound", rows)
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
            rows.push(self.sound_effect(lane, effect));
            if is_active(on_track(&lane.track), effect.module) {
                rows.extend(self.track_numbers(effect, cx));
                if effect.module == DUCK {
                    rows.extend(self.ducks(lane));
                }
            }
        }
        Some(Section::new("Track sound", rows))
    }

    fn sound_effect(&self, lane: &Lane, effect: &'static Effect) -> AnyElement {
        let is_on = is_active(on_track(&lane.track), effect.module);
        let (models, id) = (self.models.clone(), lane.track.id.clone());
        let switch = Switch::new(effect.name, effect.name, is_on, move |_, window, cx| {
            let planned = |board: &crate::timeline::board::Board, _| {
                let track = plan::track(board, &id)?;
                Ok(switch_track_effect(track, effect, !is_on))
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

    fn track_numbers(&self, effect: &'static Effect, cx: &App) -> Vec<AnyElement> {
        let params = effect.params.iter();
        let rows = params.map(|param| self.value(Value::TrackEffect(param), cx));
        rows.collect()
    }

    /// The tracks that push this one down while they sound.
    fn ducks(&self, lane: &Lane) -> Vec<AnyElement> {
        let under = ducks_under(&lane.track);
        let sounds = self
            .board
            .lanes
            .iter()
            .filter(|it| it.track.kind == TrackKind::Audio && it.track.id != lane.track.id);
        let rows = sounds.map(|other| {
            let is_in = under.contains(&other.track.id);
            let name = format!("Under {}", other.track.name);
            let (models, id): (_, Id) = (self.models.clone(), lane.track.id.clone());
            let mut next = under.clone();
            match is_in {
                true => next.retain(|it| *it != other.track.id),
                false => next.push(other.track.id.clone()),
            }
            let switch = Switch::new(
                gpui::SharedString::from(name.clone()),
                name.clone(),
                is_in,
                move |_, window, cx| {
                    let planned = |board: &crate::timeline::board::Board, _| {
                        Ok(set_ducks_under(plan::track(board, &id)?, next.clone()))
                    };
                    apply(&models, Keep::Edit, planned, window, cx);
                },
            );
            super::rows::row(name, switch)
        });
        rows.collect()
    }
}
