//! Words that are typed: of a text, or a property of a component. They show in the picture as they
//! are typed and are one edit when the field is left.

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _,
    IntoElement, ParentElement as _, SharedString, Styled as _, Subscription, Window, div, px,
};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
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
        let events = cx.subscribe_in(&input, window, move |_, input, event, window, cx| {
            let keep = match event {
                InputEvent::Change => Keep::Draft,
                InputEvent::Blur => Keep::Edit,
                _ => return,
            };
            let (words, target) = (input.read(cx).value().to_string(), wanted.clone());
            let models = models.clone();
            window.defer(cx, move |window, cx| {
                let planned = |board: &Board, _| target.plan(board, &words);
                apply(&models, keep, planned, window, cx);
            });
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

impl Inspector {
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
            .on_key_down(|event, window, cx| {
                let is_done = event.keystroke.key == "escape"
                    || (event.keystroke.key == "enter" && event.keystroke.modifiers.platform);
                if is_done {
                    cx.stop_propagation();
                    go_home(window, cx);
                }
            })
            .child(field)
            .into_any_element()
    }
}
