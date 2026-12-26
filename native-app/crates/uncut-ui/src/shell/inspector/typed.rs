//! Words that are typed: of a text, or a property of a component. They show in the picture as they
//! are typed and are one edit when the field is left.

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _,
    IntoElement, ParentElement as _, SharedString, Styled as _, Subscription, Window, div, px,
};
use gpui_kit::component::input::{Enter, Escape, InputEvent, Textarea, TextareaState};
use uncut_model::Id;

use super::Inspector;
use crate::desk::Models;
use crate::parts::{Look as _, go_home};
use crate::theme;
use crate::timeline::board::Board;
use crate::timeline::plan::{Planned, set_prop, set_text};
use crate::values::{Keep, apply};

/// What the words belong to.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Text(Id),
    Property(Id, String),
}

impl Target {
    fn plan(&self, board: &Board, words: &str) -> Planned {
        match self {
            Self::Text(id) => set_text(board, id, words),
            Self::Property(id, key) => set_prop(board, id, key, words.into()),
        }
    }
}

pub struct Typed {
    target: Target,
    input: Entity<TextareaState>,
    /// As the project has them.
    kept: String,
    _events: Subscription,
}

impl Typed {
    fn new(
        models: &Models,
        target: Target,
        kept: String,
        window: &mut Window,
        cx: &mut Context<Inspector>,
    ) -> Self {
        let shown = kept.clone();
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 6)
                .default_value(shown)
        });
        let (models, wanted) = (models.clone(), target.clone());
        let events = cx.subscribe_in(&input, window, move |this, input, event, window, cx| {
            if matches!(event, InputEvent::Blur) {
                this.finish_typing(&wanted, window, cx);
            }
            if matches!(event, InputEvent::Change) {
                let words = input.read(cx).value().to_string();
                write(&models, Keep::Draft, wanted.clone(), words, window, cx);
            }
        });
        Self {
            target,
            input,
            kept,
            _events: events,
        }
    }

    pub fn is_about(&self, selected: &[Id]) -> bool {
        let (Target::Text(id) | Target::Property(id, _)) = &self.target;
        selected.contains(id)
    }

    /// Takes what another edit made of the words, unless they are being typed.
    fn follow(&mut self, now: &str, window: &mut Window, cx: &mut App) {
        let is_typed = self.input.read(cx).focus_handle(cx).is_focused(window);
        if self.kept != now && !is_typed {
            self.kept = now.to_string();
            self.input
                .update(cx, |input, cx| input.set_value(now.to_string(), window, cx));
        }
    }
}

fn write(
    models: &Models,
    keep: Keep,
    target: Target,
    words: String,
    window: &mut Window,
    cx: &mut App,
) {
    let models = models.clone();
    window.defer(cx, move |window, cx| {
        let planned = |board: &Board, _| target.plan(board, &words);
        apply(&models, keep, planned, window, cx);
    });
}

impl Inspector {
    /// Makes one edit of what was typed, if it is new.
    fn finish_typing(&mut self, target: &Target, window: &mut Window, cx: &mut Context<Self>) {
        let Some(typed) = self.typed.iter_mut().find(|it| it.target == *target) else {
            return;
        };
        let words = typed.input.read(cx).value().to_string();
        let keep = match words == typed.kept {
            true => Keep::Nothing,
            false => Keep::Edit,
        };
        typed.kept.clone_from(&words);
        write(&self.models, keep, target.clone(), words, window, cx);
    }

    fn leave_words(&mut self, target: &Target, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        self.finish_typing(target, window, cx);
        go_home(window, cx);
    }

    /// The field of these words, the same one for as long as they are in sight.
    pub fn typed(
        &mut self,
        target: Target,
        name: SharedString,
        now: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let known = self.typed.iter().position(|it| it.target == target);
        let at = known.unwrap_or_else(|| {
            let typed = Typed::new(&self.models, target, now.to_string(), window, cx);
            self.typed.push(typed);
            self.typed.len() - 1
        });
        self.typed[at].follow(now, window, cx);
        let (target, own) = (self.typed[at].target.clone(), self.typed[at].target.clone());
        let field = Textarea::new(&self.typed[at].input)
            .appearance(false)
            .bordered(false)
            .aria_label(name.clone());
        div()
            .id(name)
            .w_full()
            .my(px(2.0))
            .px(px(2.0))
            .rounded(theme::RADIUS_CONTROL)
            .bg(theme::RAISED)
            .border_1()
            .border_color(theme::CLEAR)
            .hover(|style| style.border_color(theme::BORDER_STRONG))
            .type_size(theme::SMALL)
            .capture_action(cx.listener(move |this, _: &Escape, window, cx| {
                this.leave_words(&target, window, cx);
            }))
            .capture_action(cx.listener(move |this, enter: &Enter, window, cx| {
                if enter.secondary {
                    this.leave_words(&own, window, cx);
                }
            }))
            .child(field)
            .into_any_element()
    }
}
