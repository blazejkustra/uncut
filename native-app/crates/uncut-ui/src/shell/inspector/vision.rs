//! What a clip's effects find in its footage, and items that follow somebody or something in it.

use gpui::{
    AnyElement, App, InteractiveElement as _, IntoElement as _, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px,
};
use serde_json::{Value as Json, json};
use uncut_core::plan::{Look, has_position_keys, item_name};
use uncut_core::vision::seconds_seen;
use uncut_model::{ItemType, MediaKind};
use uncut_protocol::FoundFace;

use super::rows::{Items, note};
use super::section::Section;
use crate::desk::Models;
use crate::menus::{Why, needs_film};
use crate::number::clock;
use crate::parts::{Button, Notice, Select, Switch, words};
use crate::seen::{FACE_BLUR, Picking, Told, looked_for};
use crate::shell::transcript::progress;
use crate::theme;
use crate::timeline::plan::{Plan, set_effect_choice, used};

impl Items<'_> {
    /// Under the rows of an effect: how far looking at the footage is, and the faces to choose.
    pub fn seen_for(&self, module: &str, cx: &App) -> Vec<AnyElement> {
        let Some(media) = self.lead.media.as_ref() else {
            return Vec::new();
        };
        let effects = self.item().effects.as_deref().unwrap_or_default();
        let Some((output, mode)) = used(effects, module).and_then(looked_for) else {
            return Vec::new();
        };
        let seen = self.models.seen.read(cx);
        if let Some(told) = seen.told(&media.id, output, mode) {
            return vec![line(module, &told)];
        }
        match seen.faces(&media.id).filter(|_| module == FACE_BLUR) {
            Some(faces) => self.face_rows(faces),
            None => Vec::new(),
        }
    }

    fn param(&self, module: &str, key: &str) -> Option<Json> {
        let effects = self.item().effects.as_deref()?;
        used(effects, module)?.params.as_ref()?.get(key).cloned()
    }

    /// Those that the clip shows. None picked blurs every one.
    fn face_rows(&self, faces: Vec<FoundFace>) -> Vec<AnyElement> {
        let project = &self.board.project;
        let ends = [0.0, (self.lead.duration - 1.0).max(0.0)];
        let ends = ends.map(|local| seconds_seen(project, self.item(), local));
        let (from, to) = (ends[0].min(ends[1]), ends[0].max(ends[1]));
        let is_shown = |face: &FoundFace| face.from <= to && face.to >= from;
        let shown: Vec<_> = faces.into_iter().filter(is_shown).collect();
        if shown.is_empty() {
            return vec![note("No faces were found in this clip.")];
        }
        let picked = self.param(FACE_BLUR, "faces");
        let picked = picked.and_then(|picked| serde_json::from_value(picked).ok());
        let picked: Vec<u32> = picked.unwrap_or_default();
        let buttons = shown.iter().enumerate().map(|(index, face)| {
            let name = format!("Face {}", index + 1);
            let when = format!(
                "{name}, seen from {} to {}",
                clock(face.from),
                clock(face.to)
            );
            let is_picked = picked.contains(&face.id);
            let mut next = picked.clone();
            match is_picked {
                true => next.retain(|id| *id != face.id),
                false => next.push(face.id),
            }
            let edit = self.edit(move |board, id| {
                let faces = if next.is_empty() {
                    Json::Null
                } else {
                    json!(next)
                };
                set_effect_choice(board, id, FACE_BLUR, "faces", faces)
            });
            Button::secondary(SharedString::from(name.clone()), name)
                .named(when)
                .height(theme::DENSE)
                .on(is_picked)
                .disabled(self.locked.clone())
                .on_press(move |_, window, cx| edit(window, cx))
        });
        let title = match picked.is_empty() {
            true => "Every face is blurred. Pick some to blur only those.",
            false => "Only the picked faces are blurred.",
        };
        let buttons = div()
            .flex()
            .flex_wrap()
            .gap(px(6.0))
            .py(px(4.0))
            .children(buttons);
        vec![note(title), buttons.into_any_element()]
    }

    /// For one clip that can keep somebody in the picture, or one item that can follow something.
    pub fn following(&self, cx: &App) -> Option<Section> {
        let [_] = self.ids.as_slice() else {
            return None;
        };
        let is_video = self.item().item_type == ItemType::Clip
            && (self.lead.media.as_ref()).is_some_and(|media| media.kind == MediaKind::Video);
        let mut rows = match is_video {
            true => self.reframing(cx),
            false => self.tracking(cx),
        };
        if rows.is_empty() {
            return None;
        }
        let seen = self.models.seen.read(cx);
        rows.extend(seen.note(self.lead.id()).map(warning));
        Some(Section::new("Follow", rows))
    }

    fn reframing(&self, cx: &App) -> Vec<AnyElement> {
        let id = self.lead.id().to_owned();
        if let Some(told) = self.models.seen.read(cx).asked(&id) {
            return self.under_way(&told);
        }
        let look = Look::Reframe {
            item: id.clone(),
            zoom: None,
        };
        let why = self.board.desk().to_see(&look).err();
        let seen = self.models.seen.clone();
        let button = Button::secondary("reframe", "Reframe to follow the subject")
            .disabled(self.why_not_followed(why, cx))
            .on_press(move |_, _, cx| seen.update(cx, |seen, cx| seen.reframe(&id, cx)));
        vec![
            note(
                "Fills the picture with the clip and moves it so that whoever is in it stays in sight.",
            ),
            placed(button),
        ]
    }

    /// Why nothing can be found in the footage for these items, first what holds for all of them.
    pub fn why_not_followed(&self, why: Option<String>, cx: &App) -> Why {
        let locked = self.locked.clone().map(Into::into);
        let of_film = locked.or_else(|| needs_film(self.models, cx));
        of_film.or_else(|| why.map(Into::into))
    }

    fn tracking(&self, cx: &App) -> Vec<AnyElement> {
        let desk = self.board.desk();
        let mut rows = Vec::new();
        if desk.may_follow(self.item()) {
            rows.extend(self.object(cx));
        }
        if has_position_keys(self.item()) && desk.may_follow(self.item()) {
            let edit = self.edit(|board, id| Ok(Plan::from(board.desk().untrack(id)?)));
            let button = Button::quiet("untrack", "Remove the movement")
                .disabled(self.locked.clone())
                .on_press(move |_, window, cx| edit(window, cx));
            rows.push(placed(button));
        }
        if self.item().item_type == ItemType::Text {
            rows.extend(self.behind_person(cx));
        }
        rows
    }

    /// Which clip the object is in, and the box that has to be drawn around it.
    fn object(&self, cx: &App) -> Vec<AnyElement> {
        let id = self.lead.id().to_owned();
        let clips = self.board.desk().track_targets(&id);
        let seen = self.models.seen.read(cx);
        if let Some(told) = seen.asked(&id) {
            return self.under_way(&told);
        }
        let frame = self.models.transport.read(cx).frame().floor();
        let at_playhead = clips
            .iter()
            .position(|clip| clip.start <= frame && frame < clip.start + clip.item.duration);
        let chosen = seen.targets.get(&id);
        let chosen =
            chosen.and_then(|chosen| clips.iter().position(|clip| clip.item.id == *chosen));
        let Some(place) = chosen.or(at_playhead).or((!clips.is_empty()).then_some(0)) else {
            return Vec::new();
        };
        let ids: Vec<_> = clips.iter().map(|clip| clip.item.id.clone()).collect();
        let picking = Picking {
            item: id.clone(),
            target: ids[place].clone(),
            scales: seen.scaling.contains(&id),
        };
        if seen.picking.as_ref() == Some(&picking) {
            let model = self.models.seen.clone();
            let stop = Button::quiet("stop-picking", "Cancel")
                .on_press(move |_, _, cx| model.update(cx, |seen, cx| seen.pick(None, cx)));
            return vec![
                note("Draw a box around the object in the preview."),
                placed(stop),
            ];
        }
        let mut rows = Vec::new();
        if clips.len() > 1 {
            let project = &self.board.project;
            let names = clips.iter().map(|clip| item_name(project, clip.item));
            let (model, of) = (self.models.seen.clone(), id.clone());
            let select = Select::new(
                "follow-in",
                "In",
                names,
                Some(place),
                move |index, _, cx| {
                    model.update(cx, |seen, cx| {
                        seen.targets.insert(of.clone(), ids[index].clone());
                        cx.notify();
                    });
                },
            );
            rows.push(super::rows::row("In", select.disabled(self.locked.clone())));
        }
        let (model, of) = (self.models.seen.clone(), id);
        let scales = picking.scales;
        let switch = Switch::new("follow-size", "Its size too", scales, move |_, _, cx| {
            model.update(cx, |seen, cx| {
                match scales {
                    true => seen.scaling.remove(&of),
                    false => seen.scaling.insert(of.clone()),
                };
                cx.notify();
            });
        });
        rows.push(super::rows::row(
            "Its size too",
            switch.disabled(self.locked.clone()),
        ));
        let model = self.models.seen.clone();
        let button = Button::secondary("follow-object", "Follow an object")
            .disabled(self.why_not_followed(None, cx))
            .on_press(move |_, _, cx| {
                model.update(cx, |seen, cx| seen.pick(Some(picking.clone()), cx));
            });
        rows.push(placed(button));
        rows
    }

    pub fn under_way(&self, told: &Told) -> Vec<AnyElement> {
        let (seen, id) = (self.models.seen.clone(), self.lead.id().to_owned());
        let stop = Button::quiet("stop-following", "Cancel")
            .on_press(move |_, _, cx| seen.update(cx, |seen, cx| seen.cancel(&id, cx)));
        vec![line("following", told), placed(stop)]
    }
}

/// Under a new shape of the film: how far looking for the people in its shots is.
pub fn film_rows(models: &Models, cx: &App) -> Vec<AnyElement> {
    let Some(told) = models.seen.read(cx).film() else {
        return Vec::new();
    };
    let seen = models.seen.clone();
    let name = if told.has_failed { "Close" } else { "Cancel" };
    let end = Button::quiet("end-film", name)
        .on_press(move |_, _, cx| seen.update(cx, |seen, cx| seen.cancel_film(cx)));
    vec![line("film", &told), placed(end)]
}

pub fn placed(button: Button) -> AnyElement {
    div()
        .flex()
        .py(px(4.0))
        .child(button.height(theme::DENSE))
        .into_any_element()
}

/// Why nothing came of it.
pub fn warning(words: SharedString) -> AnyElement {
    let notice = Notice::new(words.clone(), words);
    div().py(px(4.0)).child(notice).into_any_element()
}

fn line(id: &str, told: &Told) -> AnyElement {
    if told.has_failed {
        return warning(told.text.clone());
    }
    let text = words(told.text.clone(), theme::SMALL, theme::TEXT_2).whitespace_normal();
    div()
        .id(SharedString::from(format!("seen-{id}")))
        .role(Role::Status)
        .aria_label(told.text.clone())
        .flex()
        .flex_col()
        .gap(px(4.0))
        .py(px(4.0))
        .child(text)
        .children(told.part.map(|part| progress(part as f32)))
        .into_any_element()
}
