//! What a generator can be told besides the words: size, length, voice and the like.

use gpui::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    Styled as _, div, px,
};
use uncut_protocol::{
    GenerateKind, GeneratorChoice, GeneratorInfo, GeneratorOption, GeneratorOptionKind, OptionValue,
};

use super::Generate;
use super::voice::{VOICE, has_own_voices};
use crate::making::{Choices, is_voiceover, length_name, options_of, size_name};
use crate::parts::{Look as _, Select, Switch, words};
use crate::theme;

/// What can be chosen for one option, and why it isn't all there.
struct Offered {
    choices: Vec<GeneratorChoice>,
    problem: Option<String>,
}

impl Generate {
    pub(super) fn options(
        &mut self,
        generator: &GeneratorInfo,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let size = self.size_row(generator, cx);
        let length = self.length_row(generator, cx);
        let mut rows: Vec<AnyElement> = size.into_iter().chain(length).collect();
        for option in generator.options.iter().flatten() {
            rows.push(match option.kind {
                GeneratorOptionKind::Toggle => self.toggle(generator, option, cx),
                GeneratorOptionKind::Choice => self.choice(generator, option, cx),
            });
            if option.id == VOICE && has_own_voices(generator) {
                rows.push(self.own_voices(generator, cx));
            }
        }
        if is_voiceover(&generator.id) {
            rows.push(self.place_row(cx));
        }
        if rows.is_empty() {
            return None;
        }
        let rows = div().flex().flex_col().gap(px(4.0)).children(rows);
        Some(rows.into_any_element())
    }

    fn size_row(&self, generator: &GeneratorInfo, cx: &Context<Self>) -> Option<AnyElement> {
        if generator.sizes.len() < 2 {
            return None;
        }
        let sizes = generator.sizes.clone();
        let now = self.size_of(generator);
        let chosen = sizes.iter().position(|size| Some(size) == now.as_ref());
        let names: Vec<String> = sizes.iter().map(|size| size_name(size)).collect();
        let view = cx.entity();
        let select = Select::new("size", "Size", names, chosen, move |index, _, cx| {
            view.update(cx, |this, cx| {
                this.size = sizes.get(index).cloned();
                cx.notify();
            });
        });
        Some(option_row("Size", select))
    }

    fn length_row(&self, generator: &GeneratorInfo, cx: &Context<Self>) -> Option<AnyElement> {
        if self.kind == GenerateKind::Image {
            return None;
        }
        let lengths = generator.seconds.clone()?;
        let now = self.length_of(generator);
        let chosen = lengths.iter().position(|length| Some(*length) == now);
        let names: Vec<String> = lengths.iter().map(|it| length_name(*it)).collect();
        let view = cx.entity();
        let select = Select::new("length", "Length", names, chosen, move |index, _, cx| {
            view.update(cx, |this, cx| {
                this.seconds = lengths.get(index).copied();
                cx.notify();
            });
        });
        Some(option_row("Length", select))
    }

    pub(super) fn set(&mut self, option: &str, value: OptionValue, cx: &mut Context<Self>) {
        self.options.insert(option.to_string(), value);
        cx.notify();
    }

    fn toggle(
        &self,
        generator: &GeneratorInfo,
        option: &GeneratorOption,
        cx: &Context<Self>,
    ) -> AnyElement {
        let now = options_of(generator, &self.options);
        let is_on = now.get(&option.id) == Some(&OptionValue::Toggle(true));
        let (view, id) = (cx.entity(), option.id.clone());
        let switch = Switch::new(
            SharedString::from(option.id.clone()),
            option.label.clone(),
            is_on,
            move |on, _, cx| {
                view.update(cx, |this, cx| this.set(&id, OptionValue::Toggle(on), cx));
            },
        );
        option_row(option.label.clone(), switch)
    }

    fn offered(
        &self,
        generator: &GeneratorInfo,
        option: &GeneratorOption,
        cx: &mut Context<Self>,
    ) -> Offered {
        let kept = option.choices.clone().unwrap_or_default();
        if option.dynamic != Some(true) || !generator.ready {
            return Offered {
                choices: kept,
                problem: None,
            };
        }
        self.making.update(cx, |making, cx| {
            match making.choices(&generator.id, &option.id, cx) {
                Choices::Here(found) if !found.is_empty() => Offered {
                    choices: found.clone(),
                    problem: None,
                },
                Choices::Refused(why) => Offered {
                    choices: kept,
                    problem: Some(why.clone()),
                },
                _ => Offered {
                    choices: kept,
                    problem: None,
                },
            }
        })
    }

    fn choice(
        &self,
        generator: &GeneratorInfo,
        option: &GeneratorOption,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Offered {
            mut choices,
            problem,
        } = self.offered(generator, option, cx);
        let now = match options_of(generator, &self.options).get(&option.id) {
            Some(OptionValue::Choice(value)) => Some(value.clone()),
            _ => None,
        };
        if let Some(now) = &now
            && !choices.iter().any(|it| it.value == *now)
        {
            choices.insert(0, own_choice(option, now));
        }
        let chosen = choices
            .iter()
            .position(|it| Some(&it.value) == now.as_ref());
        let names: Vec<String> = choices.iter().map(|it| it.label.clone()).collect();
        let (view, id) = (cx.entity(), option.id.clone());
        let select = Select::new(
            SharedString::from(option.id.clone()),
            option.label.clone(),
            names,
            chosen,
            move |index, _, cx| {
                let Some(choice) = choices.get(index) else {
                    return;
                };
                let value = OptionValue::Choice(choice.value.clone());
                view.update(cx, |this, cx| this.set(&id, value, cx));
            },
        );
        let row = option_row(option.label.clone(), select);
        let problem = problem.map(|why| {
            words(why, theme::SMALL, theme::TEXT_3)
                .whitespace_normal()
                .pb(px(4.0))
        });
        div().child(row).children(problem).into_any_element()
    }

    fn place_row(&self, cx: &Context<Self>) -> AnyElement {
        let view = cx.entity();
        let name = "Place at the playhead";
        let switch = Switch::new("place", name, self.places_voice, move |on, _, cx| {
            view.update(cx, |this, cx| {
                this.places_voice = on;
                cx.notify();
            });
        });
        option_row(name, switch)
    }
}

/// A value stays in the list when its service doesn't name it any more.
fn own_choice(option: &GeneratorOption, value: &str) -> GeneratorChoice {
    let mut kept = option.choices.iter().flatten();
    let kept = kept.find(|it| it.value == value).cloned();
    kept.unwrap_or_else(|| GeneratorChoice {
        value: value.to_string(),
        label: value.to_string(),
    })
}

pub(super) fn option_row(name: impl Into<SharedString>, control: impl IntoElement) -> AnyElement {
    let name = name.into();
    div()
        .id(SharedString::from(format!("row {name}")))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .min_h(px(theme::CONTROL))
        .type_size(theme::BODY)
        .child(words(name, theme::BODY, theme::TEXT_2).flex_none())
        .child(control)
        .into_any_element()
}
