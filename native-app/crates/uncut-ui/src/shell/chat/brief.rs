//! The brief of the film: what it says, and the same as fields that the user can change.

use std::sync::Arc;

use gpui::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use gpui_kit::component::input::TextareaState;

use super::PlanPage;
use super::plan_edit::textarea;
use crate::agent::{Fact, KINDS, Order, Plan, Topic};
use crate::parts::{Button, Select, words};
use crate::theme;

const NAMES: f32 = 112.0;
const FIRST_LINE: f32 = 8.0;

pub struct BriefForm {
    fields: Vec<(Topic, Entity<TextareaState>)>,
    kind: Option<usize>,
}

impl BriefForm {
    fn new(facts: &[Fact], window: &mut Window, cx: &mut Context<PlanPage>) -> Self {
        let written = |topic: Topic| {
            let fact = facts.iter().find(|fact| fact.topic == topic);
            fact.map(|fact| fact.value.clone()).unwrap_or_default()
        };
        let topics = Topic::ALL.into_iter().filter(|topic| *topic != Topic::Kind);
        let fields = topics.map(|topic| {
            let hint = if topic.is_list() {
                "One on each line"
            } else {
                ""
            };
            let field = cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(1, 8)
                    .placeholder(hint)
                    .default_value(written(topic))
            });
            (topic, field)
        });
        let kind = written(Topic::Kind);
        Self {
            fields: fields.collect(),
            kind: KINDS.iter().position(|(id, _)| *id == kind),
        }
    }

    fn facts(&self, cx: &Context<PlanPage>) -> Vec<Fact> {
        let kind = self.kind.map_or("", |at| KINDS[at].0);
        let kind = Fact {
            topic: Topic::Kind,
            value: kind.to_string(),
        };
        let fields = self.fields.iter().map(|(topic, field)| Fact {
            topic: *topic,
            value: field.read(cx).value().trim().to_string(),
        });
        std::iter::once(kind).chain(fields).collect()
    }
}

fn row(name: &'static str, value: impl IntoElement) -> impl IntoElement {
    div()
        .flex()
        .gap(px(16.0))
        .child(
            words(name, theme::BODY, theme::TEXT_3)
                .w(px(NAMES))
                .flex_none(),
        )
        .child(div().flex_1().min_w_0().child(value))
}

/// A field with its name beside its first line.
fn field_row(name: &'static str, field: impl IntoElement) -> AnyElement {
    let name = words(name, theme::BODY, theme::TEXT_3);
    div()
        .flex()
        .gap(px(16.0))
        .child(name.w(px(NAMES)).flex_none().pt(px(FIRST_LINE)))
        .child(div().flex_1().min_w_0().child(field))
        .into_any_element()
}

fn told(name: &'static str, said: String) -> AnyElement {
    let value = words(said.clone(), theme::BODY, theme::TEXT_2)
        .whitespace_normal()
        .id(name)
        .role(Role::Note)
        .aria_label(format!("{name}: {said}"));
    row(name, value).into_any_element()
}

fn first_large(text: &str) -> String {
    let mut letters = text.chars();
    let first = letters.next().map(|it| it.to_uppercase().to_string());
    first.unwrap_or_default() + letters.as_str()
}

impl PlanPage {
    /// What the agents make of the brief: how strict they are about sound, and the skills they
    /// used or should.
    fn made_with(&self, plan: &Plan, cx: &Context<Self>) -> Vec<AnyElement> {
        if plan.facts.is_empty() {
            return Vec::new();
        }
        let brand = self.models.kits.read(cx).state();
        let used = brand.map(|it| it.active.skills.clone()).unwrap_or_default();
        let sound = self.models.talk.read(cx).agents().sound(&used);
        let suggested = plan.skills.iter().filter(|id| !used.contains(id));
        let known = brand.map(|it| &it.skills[..]).unwrap_or_default();
        let named = |id: &String| known.iter().find(|it| it.id == *id);
        let used = used.iter().map(|id| match named(id) {
            Some(skill) => skill.name.clone(),
            None => id.clone(),
        });
        let suggested = suggested.filter_map(named);
        let suggested = suggested.map(|it| format!("{} (suggested)", it.name));
        let skills: Vec<_> = used.chain(suggested).collect();
        let sound = sound.map(|sound| told("Sound", first_large(&sound)));
        let skills = (!skills.is_empty()).then(|| told("Skills", skills.join(", ")));
        sound.into_iter().chain(skills).collect()
    }

    pub(super) fn brief(
        &self,
        plan: &Arc<Plan>,
        form: Option<&BriefForm>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match form {
            Some(form) => self.brief_fields(form, cx),
            None => self.brief_words(plan, cx),
        }
    }

    fn brief_words(&self, plan: &Arc<Plan>, cx: &mut Context<Self>) -> AnyElement {
        let facts = plan.facts.iter().filter(|fact| fact.topic != Topic::Film);
        let rows = facts.filter_map(|fact| {
            let said = fact.in_words()?;
            Some(told(fact.topic.name(), said))
        });
        let rows = rows.chain(self.made_with(plan, cx));
        let rows: Vec<_> = rows.collect();
        let page = cx.entity();
        let of = plan.clone();
        let edit = Button::quiet("edit-brief", "Edit the brief")
            .size(theme::SMALL)
            .on_press(move |_, window, cx| {
                page.update(cx, |page, cx| {
                    page.draft.brief = Some(BriefForm::new(&of.facts, window, cx));
                    page.begin_draft(of.clone(), cx);
                });
            });
        let can_edit = !plan.facts.is_empty() && self.can_edit(cx);
        let edit = can_edit.then(|| div().ml(px(-8.0)).flex().child(edit));
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .children(rows)
            .children(edit)
            .into_any_element()
    }

    fn brief_fields(&self, form: &BriefForm, cx: &mut Context<Self>) -> AnyElement {
        let fields = form.fields.iter();
        let fields =
            fields.map(|(topic, field)| field_row(topic.name(), textarea(field, topic.name())));
        let mut rows: Vec<_> = fields.collect();
        let page = cx.entity();
        let names = KINDS.map(|(_, name)| name);
        let kind = Select::new("brief-kind", "Kind", names, form.kind, move |at, _, cx| {
            page.update(cx, |page, cx| {
                if let Some(form) = &mut page.draft.brief {
                    form.kind = Some(at);
                }
                cx.notify();
            });
        });
        let kind = div().py(px(4.0)).flex().child(kind.otherwise("Not set"));
        rows.insert(1, field_row(Topic::Kind.name(), kind));
        div()
            .id("brief")
            .role(Role::Form)
            .aria_label("Brief")
            .flex()
            .flex_col()
            .gap(px(8.0))
            .children(rows)
            .child(self.brief_buttons(cx))
            .into_any_element()
    }

    fn brief_buttons(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let page = cx.entity();
        let cancel = Button::secondary("cancel-brief", "Cancel").on_press({
            let page = page.clone();
            move |_, _, cx| page.update(cx, Self::close_brief)
        });
        let save = Button::primary("save-brief", "Save the brief").on_press(move |_, _, cx| {
            page.update(cx, |page, cx| {
                if let Some(form) = &page.draft.brief {
                    let facts = form.facts(cx);
                    page.models.talk.read(cx).order(Order::Brief { facts });
                }
                page.close_brief(cx);
            });
        });
        div()
            .flex()
            .justify_end()
            .gap(px(8.0))
            .child(cancel)
            .child(save)
    }

    fn close_brief(&mut self, cx: &mut Context<Self>) {
        self.draft.brief = None;
        self.end_draft(cx);
    }
}
