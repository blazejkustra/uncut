//! The lists of a component: the bars of a chart, the lines of a terminal, the steps.

use gpui::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use serde_json::{Map, Value as Json, json};

use super::super::Inspector;
use super::super::rows::{Items, row};
use super::super::section::Section;
use super::super::typed::{Cell, Reads, Target};
use super::{Property, first_capital, spoken};
use crate::assets::Icon;
use crate::parts::{Button, NumberField, Select, Switch, words};
use crate::theme;
use crate::timeline::board::Board;
use crate::timeline::plan::{entries_of, set_entries, set_entry};
use crate::values::{Keep, apply, change};

/// One field of one entry.
struct Field<'a> {
    list: &'a str,
    index: usize,
    key: &'a str,
    /// Told apart from those of the other entries.
    id: SharedString,
    name: String,
    rule: &'a Json,
    now: &'a Json,
    is_required: bool,
}

/// "bars" is a "bar".
fn one_of(key: &str) -> &str {
    key.strip_suffix('s').unwrap_or(key)
}

fn required(rule: &Json) -> Vec<&str> {
    let names = rule["required"].as_array().into_iter().flatten();
    names.filter_map(Json::as_str).collect()
}

fn blank(rule: &Json) -> Json {
    let fields = required(rule).into_iter().map(|key| {
        let empty = match rule["properties"][key]["type"].as_str() {
            Some("string") => json!(""),
            Some("array") => json!([]),
            Some("boolean") => json!(false),
            _ => json!(0),
        };
        (key.to_string(), empty)
    });
    fields.collect::<Map<_, _>>().into()
}

pub(super) fn comma_separated(now: &Json) -> String {
    let entries = now.as_array().into_iter().flatten();
    let entries = entries.map(|entry| match entry.as_str() {
        Some(text) => text.to_string(),
        None => entry.to_string(),
    });
    entries.collect::<Vec<_>>().join(", ")
}

impl Items<'_> {
    fn number_of_entry(&self, field: &Field) -> AnyElement {
        let is_whole = field.rule["type"] == "integer";
        let now = field.now.as_f64();
        let shown = now.map_or("None".to_string(), |now| {
            crate::number::with_unit(now, 0.1, "")
        });
        let least = field.rule["minimum"].as_f64().unwrap_or(f64::MIN);
        let (models, id) = (self.models.clone(), self.item().id.clone());
        let (list, index, key) = (field.list.to_string(), field.index, field.key.to_string());
        NumberField::new(
            field.id.clone(),
            field.id.clone(),
            now.unwrap_or(0.0),
            shown,
            move |to, window, cx| {
                let planned = |board: &Board, now: f64, _| {
                    let now = if is_whole { now.round() } else { now };
                    let value = uncut_model::JsonField::to_value(&now);
                    set_entry(board, &id, (&list, index, &key), value)
                };
                change(&models, to, planned, window, cx);
            },
        )
        .range(least, f64::MAX)
        .without_label()
        .width(64.0)
        .disabled(self.locked.clone())
        .into_any_element()
    }

    fn choice_of_entry(&self, field: &Field) -> AnyElement {
        let choices = field.rule["enum"].as_array().cloned().unwrap_or_default();
        let names = choices
            .iter()
            .map(|it| first_capital(it.as_str().unwrap_or_default()));
        let none = (!field.is_required).then(|| "None".to_string());
        let before = usize::from(none.is_some());
        let chosen = choices
            .iter()
            .position(|it| it == field.now)
            .map(|it| it + before);
        let (models, id) = (self.models.clone(), self.item().id.clone());
        let (list, index, key) = (field.list.to_string(), field.index, field.key.to_string());
        Select::new(
            field.id.clone(),
            field.id.clone(),
            none.into_iter().chain(names).collect::<Vec<_>>(),
            chosen.or((before == 1).then_some(0)),
            move |picked, window, cx| {
                let value = picked
                    .checked_sub(before)
                    .map_or(Json::Null, |it| choices[it].clone());
                let planned = |board: &Board, _| set_entry(board, &id, (&list, index, &key), value);
                apply(&models, Keep::Edit, planned, window, cx);
            },
        )
        .disabled(self.locked.clone())
        .into_any_element()
    }

    fn switch_of_entry(&self, field: &Field) -> AnyElement {
        let is_on = field.now == &Json::Bool(true);
        let value = match (is_on, field.is_required) {
            (false, _) => Json::Bool(true),
            (true, true) => Json::Bool(false),
            (true, false) => Json::Null,
        };
        let (list, index, key) = (field.list.to_string(), field.index, field.key.to_string());
        let edit =
            self.edit(move |board, id| set_entry(board, id, (&list, index, &key), value.clone()));
        Switch::new(
            field.id.clone(),
            field.id.clone(),
            is_on,
            move |_, window, cx| {
                edit(window, cx);
            },
        )
        .disabled(self.locked.clone())
        .into_any_element()
    }
}

impl Inspector {
    fn entry_field(
        &mut self,
        items: &Items,
        field: &Field,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_choice = field.rule.get("enum").is_some();
        let control = match field.rule["type"].as_str() {
            _ if is_choice => items.choice_of_entry(field),
            Some("number" | "integer") => items.number_of_entry(field),
            Some("boolean") => items.switch_of_entry(field),
            kind => {
                let reads = match (kind, field.rule["items"]["type"].as_str()) {
                    (Some("array"), Some("number")) => Reads::Numbers,
                    (Some("array"), _) => Reads::Names,
                    _ => Reads::Words,
                };
                let now = match reads {
                    Reads::Words => field.now.as_str().unwrap_or_default().to_string(),
                    _ => comma_separated(field.now),
                };
                let target = Target::Entry(Cell {
                    item: items.item().id.clone(),
                    list: field.list.to_string(),
                    index: field.index,
                    field: field.key.to_string(),
                    reads,
                    is_required: field.is_required,
                });
                let field = self.typed(target, field.id.clone(), &now, window, cx);
                div().w(px(150.0)).child(field).into_any_element()
            }
        };
        row(field.name.clone(), control)
    }

    /// A list, with every entry's fields, a minus on each and a plus at the end.
    pub(super) fn list(
        &mut self,
        items: &Items,
        property: &Property,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Section {
        let rule = &property.rule["items"];
        let key = property.key;
        let word = one_of(key);
        let entries = entries_of(items.item(), key);
        let fields = rule["properties"].as_object();
        let needed = required(rule);
        let least = property.rule["minItems"].as_u64().unwrap_or(0) as usize;
        let most = property.rule["maxItems"].as_u64().unwrap_or(u64::MAX) as usize;
        let mut rows = Vec::new();
        for (index, entry) in entries.iter().enumerate() {
            let named = format!("{} {}", spoken(word), index + 1);
            let own: Vec<AnyElement> = fields
                .into_iter()
                .flatten()
                .map(|(name, rule)| {
                    let field = Field {
                        list: key,
                        index,
                        key: name,
                        id: format!("{named}, {}", spoken(name).to_lowercase()).into(),
                        name: spoken(name),
                        rule,
                        now: &entry[name.as_str()],
                        is_required: needed.contains(&name.as_str()),
                    };
                    self.entry_field(items, &field, window, cx)
                })
                .collect();
            rows.push(self.entry(items, key, index, named, entries.len() > least, own));
        }
        let new = blank(rule);
        let list = key.to_string();
        let add = items.edit(move |board, id| {
            set_entries(board, id, &list, |entries| entries.push(new.clone()))
        });
        let full = (entries.len() >= most).then(|| format!("There is room for {most}"));
        let plus = Button::quiet(
            SharedString::from(format!("add-{key}")),
            format!("Add {word}"),
        )
        .size(theme::SMALL)
        .with_icon(Icon::Plus)
        .disabled(full.or(items.locked.clone()))
        .on_press(move |_, window, cx| add(window, cx));
        rows.push(div().flex().py(px(4.0)).child(plus).into_any_element());
        Section::new(property.name.clone(), rows)
    }

    fn entry(
        &self,
        items: &Items,
        key: &str,
        index: usize,
        named: String,
        can_go: bool,
        fields: Vec<AnyElement>,
    ) -> AnyElement {
        let list = key.to_string();
        let remove = items.edit(move |board, id| {
            set_entries(board, id, &list, |entries| {
                if index < entries.len() {
                    entries.remove(index);
                }
            })
        });
        let kept = (!can_go).then(|| "One has to stay".to_string());
        let minus = Button::icon(
            SharedString::from(format!("remove-{key}-{index}")),
            Icon::Minus,
            format!("Remove {}", named.to_lowercase()),
        )
        .height(theme::DENSE)
        .icon_size(13.0)
        .disabled(kept.or(items.locked.clone()))
        .on_press(move |_, window, cx| remove(window, cx));
        let head = div()
            .flex()
            .items_center()
            .justify_between()
            .child(words(named.clone(), theme::SMALL, theme::TEXT_3))
            .child(minus);
        div()
            .id(SharedString::from(named.clone()))
            .role(Role::Group)
            .aria_label(named)
            .py(px(2.0))
            .child(head)
            .children(fields)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_entry_has_what_its_rule_asks_for() {
        let rule = json!({
            "required": ["label", "values", "at"],
            "properties": {
                "label": { "type": "string" }, "values": { "type": "array" },
                "at": { "type": "number" }, "accent": { "type": "boolean" },
            },
        });
        assert_eq!(blank(&rule), json!({ "label": "", "values": [], "at": 0 }));
        assert_eq!(comma_separated(&json!([1.5, 2, "three"])), "1.5, 2, three");
    }
}
