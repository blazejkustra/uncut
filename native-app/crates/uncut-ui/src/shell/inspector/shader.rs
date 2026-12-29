//! The shaders of clips. Each carries the list of its own settings.

use gpui::{AnyElement, IntoElement as _, ParentElement as _, SharedString, Styled as _, div, px};
use serde_json::Value as Json;
use uncut_model::JsonField as _;
use uncut_model::shader::SHADER_EFFECT;

use super::effects::has_effect;
use super::rows::{FIELD, Items, KEY, NAME, row};
use crate::assets::Icon;
use crate::number::with_unit;
use crate::parts::{Button, NumberField, Slider, Switch};
use crate::theme;
use crate::timeline::board::{Board, Clip};
use crate::timeline::plan::{ShaderSetting, for_all, set_shader, set_shader_value, used};
use crate::values::change;

fn param<'a>(clip: &'a Clip, key: &str) -> &'a Json {
    let used = clip
        .item
        .effects
        .as_deref()
        .and_then(|it| used(it, SHADER_EFFECT));
    let params = used.and_then(|it| it.params.as_ref());
    params.and_then(|it| it.get(key)).unwrap_or(&Json::Null)
}

pub fn shader_name(clip: &Clip) -> &str {
    param(clip, "name").as_str().unwrap_or("Shader")
}

/// A setting as its shader describes it.
struct Field<'a> {
    key: &'a str,
    label: SharedString,
    rule: &'a Json,
}

impl<'a> Field<'a> {
    fn of(rule: &'a Json) -> Option<Self> {
        let key = rule["key"].as_str()?;
        let label = rule["label"].as_str().unwrap_or(key).to_string().into();
        Some(Self { key, label, rule })
    }

    fn now(&self, clip: &Clip) -> Json {
        let own = param(clip, "values").get(self.key);
        own.unwrap_or(&self.rule["default"]).clone()
    }

    fn setting(&self, clip: &Clip) -> ShaderSetting {
        ShaderSetting {
            shader: param(clip, "shader").clone(),
            key: self.key.to_string(),
            label: self.label.to_string(),
        }
    }
}

impl Items<'_> {
    /// The clips may be drawn through different ones.
    pub fn shaders(&self) -> Vec<AnyElement> {
        let mut shaders: Vec<&Json> = Vec::new();
        for clip in self.ids.iter().filter_map(|id| self.board.clip(id)) {
            let shader = param(clip, "shader");
            if has_effect(clip, SHADER_EFFECT) && !shaders.contains(&shader) {
                shaders.push(shader);
            }
        }
        let of = |shader: &Json| {
            self.only(|clip| has_effect(clip, SHADER_EFFECT) && param(clip, "shader") == shader)
        };
        let clips = shaders.into_iter().filter_map(of);
        clips
            .flat_map(|clips| clips.shader(self.ids.len()))
            .collect()
    }

    fn shader(&self, among: usize) -> Vec<AnyElement> {
        let name = shader_name(self.lead).to_string();
        let of = name.clone();
        let remove = self.edit(move |board, id| set_shader(board, id, None, &of));
        let mut rows = vec![self.effect_title(&name, SHADER_EFFECT, among, remove)];
        if self.is_on(SHADER_EFFECT) {
            let fields = param(self.lead, "fields").as_array().into_iter().flatten();
            rows.extend(
                fields
                    .filter_map(Field::of)
                    .map(|field| self.shader_field(&field)),
            );
        }
        rows
    }

    fn shader_field(&self, field: &Field) -> AnyElement {
        let setting = field.setting(self.lead);
        if field.rule["type"] == "number" {
            return self.shader_number(field, setting);
        }
        let control = match field.rule["type"].as_str() {
            Some("color") => self
                .paint(
                    field.label.clone(),
                    |clip| field.now(clip).as_str().unwrap_or_default().to_string(),
                    move |board, id, colour| {
                        set_shader_value(board, id, &setting, colour.to_lowercase().into())
                    },
                )
                .into_any_element(),
            _ => {
                let now = self.all(|clip| field.now(clip) == Json::Bool(true));
                let is_on = now.first && now.is_same;
                let flip = self
                    .edit(move |board, id| set_shader_value(board, id, &setting, (!is_on).into()));
                let label = field.label.clone();
                Switch::new(label.clone(), label, is_on, move |_, window, cx| {
                    flip(window, cx)
                })
                .disabled(self.locked.clone())
                .into_any_element()
            }
        };
        let control = div()
            .flex()
            .min_w_0()
            .items_center()
            .gap(px(2.0))
            .children(self.shader_reset(field))
            .child(control);
        row(field.label.clone(), control)
    }

    fn shader_number(&self, field: &Field, setting: ShaderSetting) -> AnyElement {
        let number = |key: &str, otherwise: f64| field.rule[key].as_f64().unwrap_or(otherwise);
        let ends = (number("min", 0.0), number("max", 1.0));
        let step = number("step", (ends.1 - ends.0) / 100.0);
        let default = number("default", ends.0);
        let now = self.all(|clip| field.now(clip).as_f64().unwrap_or(default));
        let shown = with_unit(now.first, step, "");
        let send = {
            let (models, ids) = (self.models.clone(), self.ids.clone());
            move |to, window: &mut gpui::Window, cx: &mut gpui::App| {
                let planned = |board: &Board, now: f64, _| {
                    for_all(board, &ids, |board, id| {
                        set_shader_value(board, id, &setting, now.to_value())
                    })
                };
                change(&models, to, planned, window, cx);
            }
        };
        let id = |part: &str| SharedString::from(format!("{} {part}", field.label));
        let slider = Slider::new(
            id("slider"),
            field.label.clone(),
            ends,
            now.first,
            send.clone(),
        )
        .step(step)
        .default_value(default)
        .shown(shown.clone())
        .disabled(self.locked.is_some());
        let field_of = NumberField::new(id("field"), field.label.clone(), now.first, shown, send)
            .range(ends.0, ends.1)
            .step(step)
            .default_value(default)
            .mixed(!now.is_same)
            .leading_label(NAME, slider)
            .width(FIELD)
            .disabled(self.locked.clone());
        let reset = div()
            .flex_none()
            .size(px(KEY))
            .children(self.shader_reset(field));
        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .h(px(28.0))
            .child(field_of)
            .child(reset)
            .into_any_element()
    }

    fn shader_reset(&self, field: &Field) -> Option<Button> {
        let default = field.rule["default"].clone();
        let is_usual = self.all(|clip| field.now(clip) == default);
        if self.locked.is_some() || (is_usual.first && is_usual.is_same) {
            return None;
        }
        let setting = field.setting(self.lead);
        let edit =
            self.edit(move |board, id| set_shader_value(board, id, &setting, default.clone()));
        let label = field.label.to_lowercase();
        let id = SharedString::from(format!("reset-{}", field.key));
        let button = Button::icon(id, Icon::Undo, format!("Reset {label}"))
            .height(KEY)
            .icon_size(12.0)
            .icon_colour(theme::TEXT_3);
        Some(button.on_press(move |_, window, cx| edit(window, cx)))
    }
}
