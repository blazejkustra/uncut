//! The sections of a clip's picture.

use gpui::{AnyElement, App, IntoElement as _};
use uncut_model::{Fit, Id, ItemType, ModuleUse};

use super::effects::has_effect;
use super::rows::{Items, row};
use super::section::Section;
use crate::assets::Icon;
use crate::number;
use crate::parts::{Button, Entry, Item, Popups, Switch, go_home};
use crate::theme;
use crate::timeline::board::Clip;
use crate::timeline::plan::{self, SPEEDS, add_effect, is_ramped, remove_effect, set_look, used};
use crate::values::Value;
use crate::values::effects::{ADJUSTMENTS, CROP, LOOK, LOOK_STRENGTH, LOOKS};
use uncut_core::plan::{RAMP_PRESETS, RampPreset};

const FITS: [(Fit, &str); 3] = [
    (Fit::Contain, "Fit inside"),
    (Fit::Cover, "Fill"),
    (Fit::Fill, "Stretch"),
];

fn look_of(effects: &[ModuleUse]) -> Option<&str> {
    used(effects, LOOK)?.params.as_ref()?.get("look")?.as_str()
}

/// The look of a plugin, whose name isn't kept in the clip.
fn foreign_look(look: &str) -> Option<String> {
    if LOOKS.iter().any(|(it, _)| *it == look) {
        return None;
    }
    let name = look.rsplit(['.', '/', ':']).next().unwrap_or(look);
    let mut letters = name.chars();
    let first = letters.next()?;
    Some(
        first
            .to_uppercase()
            .chain(letters)
            .collect::<String>()
            .replace('-', " "),
    )
}

impl Items<'_> {
    pub fn transform(&self, cx: &App) -> Section {
        let is_clip = self.item().item_type == ItemType::Clip;
        let mut rows = vec![
            self.pair(Value::X, Value::Y, cx),
            self.pair(Value::Width, Value::Height, cx),
            self.value(Value::Scale, cx),
        ];
        rows.extend(self.zoom_inside());
        rows.extend([
            self.value(Value::Rotation, cx),
            self.value(Value::Opacity, cx),
        ]);
        if is_clip {
            rows.push(self.value(Value::Radius, cx));
            rows.push(self.select(
                "Framing",
                FITS.map(|(_, name)| name),
                |clip| {
                    let transform = clip.item.transform.as_ref();
                    let fit = transform.and_then(|it| it.fit).unwrap_or(Fit::Contain);
                    FITS.iter().position(|(it, _)| *it == fit)
                },
                |board, id, index| plan::set_fit(board, id, FITS[index].0),
            ));
        }
        rows.push(self.alignment());
        rows.extend(self.layer());
        rows.extend(self.keys(cx));
        let reset = self.edit(plan::reset_box);
        let is_moved = self.item().transform.is_some() || self.item().keys.is_some();
        let button = Button::icon("reset-transform", Icon::Reset, "Reset the transform")
            .icon_size(13.0)
            .height(theme::DENSE)
            .on_press(move |_, window, cx| reset(window, cx));
        let section = Section::new("Transform", rows);
        match is_moved {
            true => section.beside(button),
            false => section,
        }
    }

    fn zoom_inside(&self) -> Option<AnyElement> {
        plan::zooms_inside(self.lead)?;
        let is_inside = |clip: &Clip| plan::zooms_inside(clip) == Some(true);
        Some(self.switch("Zoom inside box", is_inside, plan::set_zooms_inside))
    }

    pub fn crop(&self, cx: &App) -> Section {
        let is_on = has_effect(self.lead, CROP.module);
        let edit = self.edit(move |board, id| match is_on {
            true => remove_effect(board, id, CROP.module),
            false => add_effect(board, id, &CROP),
        });
        let (desk, only) = (self.models.desk.clone(), self.only_picture());
        let switch = Switch::new("Crop on", "Crop", is_on, move |_, window, cx| {
            edit(window, cx);
            let item = only.clone().filter(|_| !is_on);
            desk.update(cx, |desk, cx| desk.crop_in_picture(item, cx));
        });
        let rows = match is_on {
            true => {
                let cropped = self.only(|clip| has_effect(clip, CROP.module));
                let numbers = cropped.map(|clips| clips.effect_rows(&CROP, cx));
                let in_picture = self.crop_in_picture(cx).into_iter();
                in_picture.chain(numbers.unwrap_or_default()).collect()
            }
            false => Vec::new(),
        };
        Section::new("Crop", rows).beside(switch)
    }

    /// The one item with a picture, which may have its sound beside it.
    fn only_picture(&self) -> Option<Id> {
        let clips = self.ids.iter().filter_map(|id| self.board.clip(id));
        let mut pictures = clips.filter(|clip| clip.item.item_type != ItemType::Audio);
        let first = pictures.next()?.item.id.clone();
        pictures.next().is_none().then_some(first)
    }

    /// Handles on the picture, for one clip.
    fn crop_in_picture(&self, cx: &App) -> Option<AnyElement> {
        let id = self.only_picture()?;
        let is_on = self.models.desk.read(cx).cropped.as_ref() == Some(&id);
        let words = if is_on { "Done" } else { "Crop in the picture" };
        let models = self.models.clone();
        let (start, end) = (self.lead.start, self.lead.end());
        let button = Button::secondary("crop-in-picture", words)
            .on(is_on)
            .height(theme::DENSE)
            .on_press(move |_, window, cx| {
                let frame = models.transport.read(cx).frame();
                if !is_on && !(start..end).contains(&frame) {
                    models.transport.update(cx, |it, cx| it.seek(start, cx));
                }
                let item = (!is_on).then(|| id.clone());
                models
                    .desk
                    .update(cx, |desk, cx| desk.crop_in_picture(item, cx));
                go_home(window, cx);
            });
        Some(row("", button))
    }

    pub fn speed(&self, cx: &App) -> Section {
        let mut rows = Vec::new();
        if !is_ramped(self.item()) {
            rows.push(self.speed_row(cx));
        }
        if let Some(clips) = self.only(|clip| clip.item.item_type == ItemType::Clip) {
            rows.push(clips.ramps());
            rows.push(clips.switch(
                "Backwards",
                |clip| clip.item.reverse == Some(true),
                plan::set_reverse,
            ));
        }
        rows.push(self.switch(
            "Keep the pitch",
            |clip| clip.item.keep_pitch != Some(false),
            plan::set_keeps_pitch,
        ));
        rows.extend(self.at_its_end());
        Section::new("Speed", rows)
    }

    fn speed_row(&self, cx: &App) -> AnyElement {
        let now = self.all(|clip| clip.speed());
        let speeds = SPEEDS.map(|speed| {
            let edit = self.edit(move |board, id| plan::set_speed(board, id, speed));
            (speed, std::rc::Rc::new(edit))
        });
        let presets = Button::icon("speeds", Icon::ChevronDown, "Usual speeds")
            .icon_size(13.0)
            .height(theme::DENSE)
            .disabled(self.locked.clone())
            .on_press(move |press, window, cx| {
                let entries = speeds.iter().map(|(speed, edit)| {
                    let edit = edit.clone();
                    let item = Item::new(number::speed(*speed), move |window, cx| edit(window, cx));
                    Entry::from(item.checked(now.is_same && now.first == *speed))
                });
                Popups::menu_under_right(press, entries.collect(), window, cx);
            });
        self.value_with(Value::Speed, presets.into_any_element(), cx)
    }

    fn ramps(&self) -> AnyElement {
        let names = std::iter::once("None").chain(RAMP_PRESETS.iter().map(|ramp| ramp.label));
        self.select(
            "Ramp",
            names,
            |clip| match clip.item.speed_keys.as_deref() {
                Some(keys) if is_ramped(&clip.item) => {
                    let now = RampPreset::of(keys, clip.duration)?;
                    let place = RAMP_PRESETS.iter().position(|ramp| ramp.id == now.id);
                    place.map(|it| it + 1)
                }
                _ => Some(0),
            },
            |board, id, index| {
                let ramp = index.checked_sub(1).map(|index| RAMP_PRESETS[index].id);
                plan::set_ramp(board, id, ramp)
            },
        )
    }

    pub fn adjust(&self, cx: &App) -> Section {
        let built_in = LOOKS
            .iter()
            .map(|(id, name)| (id.to_string(), name.to_string()));
        let own = self.board.project.luts.iter().flatten();
        let own = own.map(|lut| (lut.id.to_string(), lut.name.clone()));
        let effects = self.item().effects.as_deref().unwrap_or_default();
        let of_plugin = look_of(effects).and_then(|look| {
            let is_own = self
                .board
                .project
                .luts
                .iter()
                .flatten()
                .any(|lut| lut.id == look);
            let name = foreign_look(look).filter(|_| !is_own)?;
            Some((look.to_string(), name))
        });
        let foreign = of_plugin.as_ref().map(|(id, _)| id.clone());
        let (ids, names): (Vec<_>, Vec<_>) = built_in.chain(own).chain(of_plugin).unzip();
        let known = ids.clone();
        let look = self.select(
            "Look",
            std::iter::once("None".to_string()).chain(names),
            |clip| {
                let effects = clip.item.effects.as_deref().unwrap_or_default();
                match look_of(effects) {
                    None => Some(0),
                    Some(look) => known.iter().position(|id| id == look).map(|at| at + 1),
                }
            },
            move |board, id, index| {
                let look = index.checked_sub(1).map(|index| &ids[index]);
                match look.is_some() && look == foreign.as_ref() {
                    true => Ok(plan::Plan::default()),
                    false => set_look(board, id, look.map(String::as_str)),
                }
            },
        );
        let mut rows = vec![look];
        if let Some(clips) = self.only(|clip| has_effect(clip, LOOK)) {
            rows.push(clips.value(Value::Effect(&LOOK_STRENGTH), cx));
        }
        rows.extend(self.numbers(&ADJUSTMENTS, cx));
        Section::new("Adjust", rows)
    }

    /// None where nothing lies right before the clip.
    pub fn track(&self) -> Option<Section> {
        let lane = self.board.lane_of(self.lead.id())?;
        let track = &lane.track;
        let models = self.models;
        let switch = |name: &'static str, which: plan::Switch| {
            let is_on = which.is_on(track);
            let (session, id) = (models.session.clone(), track.id.clone());
            row(
                name,
                Switch::new(name, name, is_on, move |_, window, cx| {
                    session.update(cx, |session, cx| {
                        if let Some(board) = session.kept_board() {
                            session.edit(plan::flip(&board, &id, which), window, cx);
                        }
                    });
                }),
            )
        };
        let mut rows = vec![super::rows::fact("Name", track.name.clone())];
        match lane.kind {
            crate::timeline::board::LaneKind::Sound => {
                rows.push(switch("Mute", plan::Switch::Mute));
                rows.push(switch("Solo", plan::Switch::Solo));
            }
            _ => rows.push(switch("Hide", plan::Switch::Hidden)),
        }
        rows.push(switch("Lock", plan::Switch::Locked));
        Some(Section::new("Track", rows))
    }
}
