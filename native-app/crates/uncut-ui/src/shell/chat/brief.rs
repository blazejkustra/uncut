//! The brief of the film: what it says, and the same as fields that the user can change.

use gpui::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use gpui_kit::component::input::{Textarea, TextareaState};

use super::PlanPage;
use crate::agent::{Fact, KINDS, Order, Plan, Topic};
use crate::parts::{Button, Look as _, Select, words};
use crate::theme;

const NAMES: f32 = 112.0;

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

impl PlanPage {
    pub(super) fn brief(&self, plan: &Plan, cx: &mut Context<Self>) -> AnyElement {
        match &self.brief {
            Some(form) => self.brief_fields(form, cx),
            None => Self::brief_words(plan, cx),
        }
    }

    fn brief_words(plan: &Plan, cx: &mut Context<Self>) -> AnyElement {
        let facts = plan.facts.iter().filter(|fact| fact.topic != Topic::Film);
        let rows = facts.filter_map(|fact| {
            let said = fact.in_words()?;
            let value = words(said.clone(), theme::BODY, theme::TEXT_2)
                .whitespace_normal()
                .id(fact.topic.name())
                .role(Role::Note)
                .aria_label(format!("{}: {said}", fact.topic.name()));
            Some(row(fact.topic.name(), value))
        });
        let page = cx.entity();
        let facts = plan.facts.clone();
        let edit = Button::quiet("edit-brief", "Edit the brief")
            .size(theme::SMALL)
            .on_press(move |_, window, cx| {
                page.update(cx, |page, cx| {
                    page.brief = Some(BriefForm::new(&facts, window, cx));
                    cx.notify();
                });
            });
        let edit = (!plan.facts.is_empty()).then(|| div().ml(px(-8.0)).flex().child(edit));
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .children(rows)
            .children(edit)
            .into_any_element()
    }

    fn brief_fields(&self, form: &BriefForm, cx: &mut Context<Self>) -> AnyElement {
        let fields = form.fields.iter().map(|(topic, field)| {
            let field = Textarea::new(field)
                .appearance(false)
                .bordered(false)
                .aria_label(topic.name());
            let field = div()
                .rounded(theme::RADIUS_CONTROL)
                .bg(theme::RAISED)
                .px(px(4.0))
                .type_size(theme::BODY)
                .child(field);
            row(topic.name(), field).into_any_element()
        });
        let mut rows: Vec<_> = fields.collect();
        let page = cx.entity();
        let names = KINDS.map(|(_, name)| name);
        let kind = Select::new("brief-kind", "Kind", names, form.kind, move |at, _, cx| {
            page.update(cx, |page, cx| {
                if let Some(form) = &mut page.brief {
                    form.kind = Some(at);
                }
                cx.notify();
            });
        });
        let kind = row(Topic::Kind.name(), kind.otherwise("Not set"));
        rows.insert(1, kind.into_any_element());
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
        let cancel = Button::quiet("cancel-brief", "Cancel").on_press({
            let page = page.clone();
            move |_, _, cx| page.update(cx, Self::close_brief)
        });
        let save = Button::secondary("save-brief", "Save the brief").on_press(move |_, _, cx| {
            page.update(cx, |page, cx| {
                if let Some(form) = &page.brief {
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
        self.brief = None;
        cx.notify();
    }
}
