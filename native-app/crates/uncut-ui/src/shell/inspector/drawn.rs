//! The properties of a component, as its module describes them.

use gpui::{AnyElement, App, Context, SharedString, Window};
use serde_json::Value as Json;
use uncut_model::Object;

use super::Inspector;
use super::rows::{Items, fact, row};
use super::section::Section;
use super::typed::Target;
use crate::parts::NumberField;
use crate::timeline::board::Clip;
use crate::timeline::plan::set_prop;
use crate::values::{Value, change};

/// One property: its name for people, its rule, and what it is now.
struct Property<'a> {
    key: &'a str,
    name: String,
    rule: &'a Json,
    now: Json,
}

/// "strokeWidth" is "Stroke width".
fn spoken(key: &str) -> String {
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

fn length_of(now: &Json) -> String {
    match now {
        Json::Array(all) if all.len() == 1 => "1 entry".to_string(),
        Json::Array(all) => format!("{} entries", all.len()),
        Json::Object(_) => "Set".to_string(),
        _ => "None".to_string(),
    }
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
        row(name, field)
    }

    fn property(&self, property: &Property, defaults: &Json) -> AnyElement {
        let name = property.name.clone();
        let key = property.key.to_string();
        let read = {
            let (key, defaults) = (key.clone(), defaults.clone());
            move |clip: &Clip| now_of(clip, &defaults, &key)
        };
        if let Some(choices) = property.rule["enum"].as_array().cloned() {
            let names: Vec<String> = choices
                .iter()
                .map(|choice| first_capital(choice.as_str().unwrap_or_default()))
                .collect();
            let known = choices.clone();
            return self.select(
                name,
                names,
                move |clip| {
                    let now = read(clip);
                    known.iter().position(|it| *it == now)
                },
                move |board, id, index| set_prop(board, id, &key, choices[index].clone()),
            );
        }
        if is_colour(property.rule, &property.now) {
            return self.colour(
                name,
                move |clip| read(clip).as_str().unwrap_or("fg").to_string(),
                move |board, id, colour| set_prop(board, id, &key, colour.into()),
            );
        }
        match property.rule["type"].as_str() {
            Some("number" | "integer") => self.number(property),
            Some("boolean") => {
                let is_on = property.now == Json::Bool(true);
                let edit =
                    self.edit(move |board, id| set_prop(board, id, &key, Json::Bool(!is_on)));
                let id = SharedString::from(name.clone());
                let flip = crate::parts::Switch::new(id, name.clone(), is_on, {
                    move |_, window, cx| edit(window, cx)
                });
                row(name, flip)
            }
            _ => fact(name, length_of(&property.now)),
        }
    }

    pub fn graphic_layout(&self, cx: &App) -> Section {
        let rows = vec![
            self.pair(Value::X, Value::Y, cx),
            self.pair(Value::Width, Value::Height, cx),
            self.value(Value::Opacity, cx),
        ];
        Section::new("Layout", rows)
    }
}

impl Inspector {
    /// The component's own properties, in the order of its module.
    pub fn properties(
        &mut self,
        items: &Items,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Section> {
        let modules = self.models.modules.clone();
        let manifest = &modules.get(items.item().component.as_ref()?)?.manifest;
        let rules: &Object = manifest.get("params")?.get("properties")?.as_object()?;
        let none = Json::Null;
        let component = manifest.get("component");
        let defaults = component.and_then(|it| it.get("defaults")).unwrap_or(&none);
        let mut rows = Vec::new();
        for (key, rule) in rules
            .iter()
            .filter(|(_, rule)| rule["x-control"] != "hidden")
        {
            let property = Property {
                key,
                name: spoken(key),
                now: now_of(items.lead, defaults, key),
                rule,
            };
            let is_words = rule["type"] == "string" && rule.get("enum").is_none();
            if is_words && !is_colour(rule, &property.now) {
                let target = Target::Property(items.lead.item.id.clone(), key.clone());
                let now = property.now.as_str().unwrap_or_default().to_string();
                let name = SharedString::from(property.name.clone());
                let field = self.typed(target, name.clone(), &now, window, cx);
                rows.push(super::rows::over(name, field));
            } else {
                rows.push(items.property(&property, defaults));
            }
        }
        let name = manifest
            .get("name")
            .and_then(Json::as_str)
            .unwrap_or("Graphic");
        Some(Section::new(name.to_string(), rows))
    }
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
