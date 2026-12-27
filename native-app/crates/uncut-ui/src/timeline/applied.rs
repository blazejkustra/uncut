//! What the Effects section puts on a clip or a cut, by a click or by dragging it there.

use std::sync::Arc;

use uncut_core::plan::agent::ShaderDef;
use uncut_core::plan::transition_name;
use uncut_model::shader::SHADER_EFFECT;
use uncut_model::{Id, Item, ItemType, Op, ProjectLut};

use super::board::{Board, Clip};
use super::cuts::{drop_transition, put_transition};
use super::plan::{
    Drop, Ghost, OwnLook, Planned, add_effect, for_all, is_active, remove_effect, set_look,
    set_own_look, set_shader, used,
};
use crate::values::effects::{Effect, LOOK, LOOKS};
use crate::values::shaders::usual;

#[derive(Clone)]
pub enum Applied {
    Transition(&'static str),
    Look(&'static str),
    Lut(Arc<ProjectLut>),
    /// Of a plugin.
    OwnLook(&'static OwnLook),
    Effect(&'static Effect),
    Shader(&'static ShaderDef),
}

const NO_CLIP: &str = "Drop it on a clip with a picture.";
const NO_CUT: &str = "Drop it on a cut in the timeline.";

pub fn has_picture(clip: &Clip) -> bool {
    matches!(clip.item.item_type, ItemType::Clip | ItemType::Sequence)
}

impl Applied {
    pub fn name(&self) -> &str {
        match self {
            Self::Transition(module) => transition_name(module),
            Self::Look(look) => {
                let known = LOOKS.iter().find(|(id, _)| id == look);
                known.map_or(look, |(_, name)| *name)
            }
            Self::Lut(lut) => &lut.name,
            Self::OwnLook(look) => &look.name,
            Self::Effect(effect) => effect.name,
            Self::Shader(shader) => &shader.name,
        }
    }

    pub fn is_on(&self, item: &Item) -> bool {
        let effects = item.effects.as_deref().unwrap_or_default();
        let param = |module: &str, key: &str, value: &str| {
            let params = used(effects, module).and_then(|it| it.params.as_ref());
            let now = params.and_then(|params| params.get(key)?.as_str());
            now == Some(value)
        };
        match self {
            Self::Transition(module) => {
                let now = item.transition_in.as_ref();
                now.is_some_and(|now| now.module == *module)
            }
            Self::Look(look) => param(LOOK, "look", look),
            Self::Lut(lut) => param(LOOK, "look", &lut.id),
            Self::OwnLook(look) => param(LOOK, "look", &look.id),
            Self::Effect(effect) => is_active(effects, effect.module),
            Self::Shader(shader) => param(SHADER_EFFECT, "shader", &shader.id),
        }
    }

    pub fn put_on(&self, board: &Board, id: &str) -> Planned {
        match self {
            Self::Transition(module) => put_transition(board, id, module, None),
            Self::Look(look) => set_look(board, id, Some(look)),
            Self::Lut(lut) => set_look(board, id, Some(&lut.id)),
            Self::OwnLook(look) => set_own_look(board, id, look),
            Self::Effect(effect) => add_effect(board, id, effect),
            Self::Shader(shader) => set_shader(board, id, usual(shader), &shader.name),
        }
    }

    fn take_off(&self, board: &Board, id: &str) -> Planned {
        match self {
            Self::Transition(_) => super::plan::set_transition(board, id, None),
            Self::Look(_) | Self::OwnLook(_) | Self::Lut(_) => set_look(board, id, None),
            Self::Effect(effect) => remove_effect(board, id, effect.module),
            Self::Shader(shader) => set_shader(board, id, None, &shader.name),
        }
    }

    /// On all of them, or off when all of them have it.
    pub fn switch(&self, board: &Board, ids: &[Id]) -> Planned {
        let has_it = |id: &Id| board.clip(id).is_some_and(|clip| self.is_on(&clip.item));
        let is_everywhere = ids.iter().all(has_it);
        for_all(board, ids, |board, id| match is_everywhere {
            true => self.take_off(board, id),
            false => self.put_on(board, id),
        })
    }

    /// When it is let go over the picture, where this clip is the topmost.
    pub fn drop_on_picture(&self, board: &Board, clip: Option<&Id>) -> Planned {
        if matches!(self, Self::Transition(_)) {
            return Err(NO_CUT.to_string());
        }
        self.put_on(board, clip.ok_or(NO_CLIP)?)
    }

    /// Where it would go when it is let go over a lane, with an outline there.
    pub fn drop_on(&self, board: &Board, drop: Drop, frame: f64, seconds: Option<f64>) -> Planned {
        if let Self::Transition(module) = self {
            return on_cut(board, module, seconds, frame);
        }
        let Drop::Lane(lane) = drop else {
            return Err(NO_CLIP.to_string());
        };
        let mut clips = board.lanes.get(lane).into_iter().flat_map(|it| &it.clips);
        let under = clips.find(|clip| clip.holds(frame) && has_picture(clip));
        let clip = under.ok_or(NO_CLIP)?;
        let mut plan = self.put_on(board, clip.id())?;
        plan.ghosts = vec![Ghost {
            lane,
            is_new: false,
            start: clip.start,
            duration: clip.duration,
            name: String::new(),
        }];
        plan.select = vec![clip.item.id.clone()];
        Ok(plan)
    }
}

fn on_cut(board: &Board, module: &str, seconds: Option<f64>, frame: f64) -> Planned {
    let mut plan = drop_transition(board, module, seconds, frame)?;
    let Some(Op::SetTransition(op)) = plan.ops.first() else {
        return Ok(plan);
    };
    let length = op.transition["duration"].as_f64();
    if let (Some(at), Some(length)) = (board.find(&op.item), length) {
        plan.ghosts = vec![Ghost {
            lane: at.lane,
            is_new: false,
            start: board.at(at).start - length / 2.0,
            duration: length,
            name: String::new(),
        }];
    }
    Ok(plan)
}
