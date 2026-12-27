//! The properties of a component, as its module describes them.

mod device;
mod lists;

use gpui::{
    AnyElement, App, Context, IntoElement, ParentElement as _, SharedString, Styled as _, Window,
    div, px,
};
use serde_json::{Value as Json, json};
use uncut_model::MediaKind;

use uncut_components::{platform_name, stickers};

use self::device::DEVICE_FRAME;
use super::Inspector;
use super::rows::{Items, row};
use super::section::Section;
use super::typed::Target;
use crate::assets::Icon;
use crate::parts::{Button, NumberField, Select, words};
use crate::theme;
use crate::timeline::board::{Board, Clip};
use crate::timeline::plan::{for_all, set_prop};
use crate::values::{Keep, Value, apply, change};

/// One property: its name for people, its rule, and what it is now.
struct Property<'a> {
    key: &'a str,
    name: String,
    rule: &'a Json,
    now: Json,
    /// What its reset gives it. None when it has its default already.
    back_to: Option<Json>,
    /// It can be left out, and is by default.
    back_to_nothing: bool,
}

/// The parts of a component's section, in this order.
const GROUPS: [&str; 4] = ["Content", "Style", "Layout", "Motion"];
/// Pictures that a component can draw.
const PICTURES: [&str; 7] = ["svg", "png", "jpg", "jpeg", "gif", "webp", "bmp"];

fn group_of(rule: &Json) -> &str {
    let is_choice = rule.get("enum").is_some() || rule["x-control"] == "color";
    match (rule["x-group"].as_str(), rule["type"].as_str()) {
        (Some(group), _) => group,
        _ if is_choice => GROUPS[1],
        (_, Some("boolean")) => GROUPS[1],
        (_, Some("number" | "integer")) => GROUPS[2],
        _ => GROUPS[0],
    }
}

fn is_list(rule: &Json) -> bool {
    rule["type"] == "array" && rule["items"].get("properties").is_some()
}

/// "strokeWidth" is "Stroke width".
fn spoken(key: &str) -> String {
    match key {
        "color" => return "Colour".to_string(),
        "url" => return "Address".to_string(),
        "typeFrom" => return "Types from".to_string(),
        "max" => return "Full bar at".to_string(),
        "at" => return "At frame".to_string(),
        "todo" => return "Still to do".to_string(),
        "cum" => return "Tokens so far".to_string(),
        "t" => return "Second".to_string(),
        _ => {}
    }
    let mut name = String::new();
    for letter in key.chars() {
        match letter.is_uppercase() {
            true => {
                name.push(' ');
                name.extend(letter.to_lowercase());
            }
            false => name.push(letter),
        }
    }
    let first = name.chars().next().map(|it| it.to_uppercase().to_string());
    let rest: String = name.chars().skip(1).collect();
    format!("{}{rest}", first.unwrap_or_default())
}

fn first_capital(word: &str) -> String {
    spoken(&word.replace(['-', '_'], " "))
}

fn now_of(clip: &Clip, defaults: &Json, key: &str) -> Json {
    let own = clip.item.props.as_ref().and_then(|props| props.get(key));
    own.or(defaults.get(key)).cloned().unwrap_or(Json::Null)
}

fn is_colour(rule: &Json, now: &Json) -> bool {
    let is_number = now.as_str().is_some_and(|text| text.starts_with('#'));
    rule["x-control"] == "color" || (rule["type"] == "string" && is_number)
}

/// What a choice is called: a drawing and a platform by their names.
fn choice_name(key: &str, choice: &str) -> String {
    let drawing = || {
        let known = format!("art:{choice}");
        let mut all = stickers().iter();
        Some(all.find(|sticker| sticker.key == known)?.name.clone())
    };
    let own = match key {
        "art" => drawing(),
        "platform" => platform_name(choice).map(str::to_string),
        _ => None,
    };
    own.unwrap_or_else(|| first_capital(choice))
}

impl Items<'_> {
    fn number(&self, property: &Property) -> AnyElement {
        let rule = property.rule;
        let limit = |key: &str, otherwise: f64| rule[key].as_f64().unwrap_or(otherwise);
        let (least, most) = (limit("minimum", 0.0), limit("maximum", f64::MAX));
        let step = match (rule["type"] == "integer", most - least) {
            (true, _) => 1.0,
            (_, room) if room <= 4.0 => 0.05,
            (_, room) if room <= 20.0 => 0.1,
            _ => 1.0,
        };
        let now = property.now.as_f64().unwrap_or(least);
        let unit = rule["x-unit"].as_str().unwrap_or_default();
        let shown = crate::number::with_unit(now, step, unit);
        let name = SharedString::from(property.name.clone());
        let (models, id) = (self.models.clone(), self.lead.item.id.clone());
        let key = property.key.to_string();
        let field = NumberField::new(name.clone(), name.clone(), now, shown, {
            move |to, window, cx| {
                let planned = |board: &crate::timeline::board::Board, now: f64, _| {
                    set_prop(board, &id, &key, uncut_model::JsonField::to_value(&now))
                };
                change(&models, to, planned, window, cx);
            }
        });
        let field = field
            .range(least, most)
            .step(step)
            .without_label()
            .width(64.0);
        self.resettable(property, field.disabled(self.locked.clone()))
    }

    /// The way back to the component's own value, while it has another one.
    fn reset(&self, property: &Property) -> Option<Button> {
        let back_to = property.back_to.clone().filter(|_| self.locked.is_none())?;
        let key = property.key.to_string();
        let edit = self.edit(move |board, id| set_prop(board, id, &key, back_to.clone()));
        let reset = Button::icon(
            SharedString::from(format!("reset-{}", property.key)),
            Icon::Undo,
            format!("Reset {}", property.name.to_lowercase()),
        );
        let reset = reset
            .height(theme::DENSE)
            .icon_size(12.0)
            .icon_colour(theme::TEXT_3);
        Some(reset.on_press(move |_, window, cx| edit(window, cx)))
    }

    fn resettable(&self, property: &Property, control: impl IntoElement) -> AnyElement {
        let control = div()
            .flex()
            .min_w(px(0.0))
            .items_center()
            .gap(px(2.0))
            .children(self.reset(property))
            .child(control);
        row(property.name.clone(), control)
    }

    /// A picture of the project, for a logo or a frame.
    fn picture(&self, property: &Property) -> AnyElement {
        let media = self.board.project.media.iter();
        let is_drawn = |path: &str| {
            let ending = path.rsplit('.').next().unwrap_or_default();
            PICTURES.contains(&ending.to_lowercase().as_str())
        };
        let pictures: Vec<_> = media
            .filter(|media| media.kind == MediaKind::Image && is_drawn(&media.path))
            .collect();
        let none = if pictures.is_empty() {
            "No pictures"
        } else {
            "None"
        };
        let names = std::iter::once(none.to_string());
        let names = names.chain(pictures.iter().map(|media| media.name.clone()));
        let now = property.now["media"].as_str();
        let chosen = pictures
            .iter()
            .position(|media| Some(media.id.as_str()) == now);
        let ids: Vec<_> = pictures.iter().map(|media| media.id.clone()).collect();
        let (models, all) = (self.models.clone(), self.ids.clone());
        let key = property.key.to_string();
        let select = Select::new(
            SharedString::from(property.name.clone()),
            property.name.clone(),
            names.collect::<Vec<_>>(),
            Some(chosen.map_or(0, |index| index + 1)),
            move |index, window, cx| {
                let media = index.checked_sub(1).map(|index| ids[index].clone());
                let value = media.map_or(Json::Null, |media| json!({ "media": media }));
                let planned = |board: &Board, _| {
                    for_all(board, &all, |board, id| {
                        set_prop(board, id, &key, value.clone())
                    })
                };
                apply(&models, Keep::Edit, planned, window, cx);
            },
        );
        row(property.name.clone(), select.disabled(self.locked.clone()))
    }

    fn property(&self, property: &Property, defaults: &Json) -> AnyElement {
        let name = SharedString::from(property.name.clone());
        let key = property.key.to_string();
        let read = {
            let (key, defaults) = (key.clone(), defaults.clone());
            move |clip: &Clip| now_of(clip, &defaults, &key)
        };
        if let Some(choices) = property.rule["enum"].as_array().cloned() {
            let names = choices
                .iter()
                .map(|choice| choice.as_str().unwrap_or_default());
            let names = names.map(|choice| choice_name(&key, choice));
            let none = property.back_to_nothing.then(|| "None".to_string());
            let before = usize::from(none.is_some());
            let known = choices.clone();
            let choice = self.choice(
                name,
                none.into_iter().chain(names).collect::<Vec<_>>(),
                move |clip| {
                    let now = read(clip);
                    let known = known.iter().position(|it| *it == now);
                    known.map(|it| it + before).or((before == 1).then_some(0))
                },
                move |board, id, index| {
                    let choice = index.checked_sub(before);
                    let choice = choice.map_or(Json::Null, |index| choices[index].clone());
                    set_prop(board, id, &key, choice)
                },
            );
            return self.resettable(property, choice);
        }
        if is_colour(property.rule, &property.now) {
            let paint = self.paint(
                name,
                move |clip| read(clip).as_str().unwrap_or_default().to_string(),
                move |board, id, colour| set_prop(board, id, &key, colour.into()),
            );
            return self.resettable(property, paint);
        }
        match property.rule["type"].as_str() {
            Some("number" | "integer") => self.number(property),
            Some("boolean") => {
                let is_on = property.now == Json::Bool(true);
                let edit =
                    self.edit(move |board, id| set_prop(board, id, &key, Json::Bool(!is_on)));
                let flip = crate::parts::Switch::new(name.clone(), name, is_on, {
                    move |_, window, cx| edit(window, cx)
                });
                self.resettable(property, flip.disabled(self.locked.clone()))
            }
            _ => self.picture(property),
        }
    }

    pub fn graphic_layout(&self, cx: &App) -> Section {
        let placed = self.placed();
        let mut rows = Vec::new();
        if let Some(placed) = &placed {
            rows.push(placed.pair(Value::X, Value::Y, cx));
            rows.push(placed.pair(Value::Width, Value::Height, cx));
            rows.push(placed.value(Value::Rotation, cx));
        }
        rows.push(self.value(Value::Opacity, cx));
        rows.extend(placed.as_ref().map(Items::alignment));
        rows.extend(self.layer());
        rows.extend(placed.and_then(|placed| placed.keys(cx)));
        Section::new("Layout", rows)
    }
}

impl Inspector {
    /// The component's own properties by their groups, and its lists.
    pub fn properties(
        &mut self,
        items: &Items,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Section> {
        let modules = self.models.modules.clone();
        let component = items.item().component.as_deref().unwrap_or_default();
        let Some(manifest) = modules.get(component).map(|module| &module.manifest) else {
            return Vec::new();
        };
        let known = |key: &str| manifest.get(key).unwrap_or(&Json::Null);
        let params = known("params");
        let defaults = &known("component")["defaults"];
        let is_device = component == DEVICE_FRAME;
        let mut parts: Vec<(&str, Vec<AnyElement>)> = Vec::new();
        let mut lists = Vec::new();
        for (key, rule) in params["properties"].as_object().into_iter().flatten() {
            let is_skipped = rule["x-control"] == "hidden" || (is_device && key == "device");
            if is_skipped {
                continue;
            }
            let property = Property::of(items.lead, key, rule, params, defaults);
            if is_list(rule) {
                lists.push(self.list(items, &property, window, cx));
                continue;
            }
            let row = self.property_row(items, &property, defaults, window, cx);
            let group = group_of(rule);
            match parts.iter_mut().find(|(name, _)| *name == group) {
                Some((_, rows)) => rows.push(row),
                None => parts.push((group, vec![row])),
            }
        }
        let place = |name: &str| GROUPS.iter().position(|group| *group == name);
        parts.sort_by_key(|(name, _)| place(name).unwrap_or(GROUPS.len()));
        let has_parts = parts.len() > 1;
        let rows = parts.into_iter().flat_map(|(name, rows)| {
            let head = has_parts.then(|| part(name));
            head.into_iter().chain(rows)
        });
        let device = is_device.then(|| items.device());
        let name = known("name").as_str().unwrap_or("Graphic").to_string();
        let own = Section::new(name, device.into_iter().chain(rows).collect());
        let screen = (is_device && items.ids.len() == 1).then(|| items.screen());
        std::iter::once(own).chain(lists).chain(screen).collect()
    }

    fn property_row(
        &mut self,
        items: &Items,
        property: &Property,
        defaults: &Json,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rule = property.rule;
        let is_names = rule["type"] == "array";
        let is_words = rule["type"] == "string" && rule.get("enum").is_none();
        if !is_names && (!is_words || is_colour(rule, &property.now)) {
            return items.property(property, defaults);
        }
        let id = items.item().id.clone();
        let (target, now) = match is_names {
            true => (
                Target::Names(id, property.key.to_string()),
                lists::comma_separated(&property.now),
            ),
            false => (
                Target::Property(id, property.key.to_string()),
                property.now.as_str().unwrap_or_default().to_string(),
            ),
        };
        let name = SharedString::from(property.name.clone());
        let field = self.typed(target.clone(), name.clone(), &now, window, cx);
        if self.writes.take_if(|id| *id == items.item().id).is_some() {
            self.write_in(&target, window, cx);
        }
        let head = div()
            .flex()
            .items_center()
            .justify_between()
            .min_h(px(18.0))
            .child(words(name, theme::SMALL, theme::TEXT_2))
            .children(items.reset(property));
        div()
            .flex()
            .flex_col()
            .py(px(4.0))
            .gap(px(2.0))
            .child(head)
            .child(field)
            .into_any_element()
    }
}

impl<'a> Property<'a> {
    fn of(clip: &Clip, key: &'a str, rule: &'a Json, params: &Json, defaults: &Json) -> Self {
        let mut required = params["required"].as_array().into_iter().flatten();
        let is_required = required.any(|name| name == key);
        let own = clip.item.props.as_ref().and_then(|props| props.get(key));
        let default = defaults.get(key);
        let differs = own.is_some_and(|own| Some(own) != default);
        let can_go_back = default.is_some() || !is_required;
        Self {
            key,
            name: spoken(key),
            rule,
            now: now_of(clip, defaults, key),
            back_to: (differs && can_go_back).then(|| default.cloned().unwrap_or(Json::Null)),
            back_to_nothing: default.is_none() && !is_required,
        }
    }
}

fn part(name: &str) -> AnyElement {
    words(name.to_string(), theme::SMALL, theme::TEXT_3)
        .pt(px(8.0))
        .pb(px(2.0))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_read_as_words() {
        assert_eq!(spoken("strokeWidth"), "Stroke width");
        assert_eq!(first_capital("teal-orange"), "Teal orange");
    }
}
